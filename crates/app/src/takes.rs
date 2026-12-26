use std::path::{Path, PathBuf};

use iced::Task;
use zeststepper_audio::wav::{Depth, write_all};
use zeststepper_audio::{Capture, Recording};
use zeststepper_dsp::{Sample, beat, stretch};
use zeststepper_model::{ClipId, Project, SampleId, TICKS_PER_QUARTER, TempoMap, Tick, TrackId};

use crate::app::App;
use crate::edit::free_lane;
use crate::message::Message;
use crate::presets::file_name;

const SHORTEST: f64 = 0.2;
const LONGEST_LOOP: f64 = 40.0;
const QUARTER: f64 = TICKS_PER_QUARTER as f64;

fn cut(take: &Recording, from: f64, to: f64, start: f64) -> Recording {
    let at = |seconds: f64| ((seconds * take.rate as f64).round().max(0.0) as usize).min(take.left.len());
    let (from, to) = (at(from), at(to).max(at(from)));
    let part = |side: &[f32]| side[from..to].to_vec();
    Recording { left: part(&take.left), right: part(&take.right), rate: take.rate, start_quarter: start / QUARTER, has_gaps: take.has_gaps }
}

pub fn passes(take: Recording, region: Option<(Tick, Tick)>, punches: bool, tempo: &TempoMap) -> Vec<Recording> {
    let at = |tick: f64| tempo.seconds_at(tick);
    let Some((from, to)) = region.map(|r| (r.0 as f64, r.1 as f64)) else { return vec![take] };
    let start = take.start_quarter * QUARTER;
    if punches {
        let begin = start.max(from);
        let part = cut(&take, at(begin) - at(start), at(to) - at(start), begin);
        return if part.left.is_empty() { Vec::new() } else { vec![part] };
    }
    if at(to) - at(from) < SHORTEST {
        return vec![take];
    }
    let whole = take.left.len() as f64 / take.rate as f64;
    let mut begin = if start > to - 1.0 { from } else { start };
    let (mut list, mut passed) = (Vec::new(), 0.0);
    while passed < whole && (list.is_empty() || whole - passed > SHORTEST) {
        let next = passed + at(to) - at(begin);
        list.push(cut(&take, passed, next, begin));
        (passed, begin) = (next, from);
    }
    list
}

pub fn in_tempo(sound: Sample, bpm: f64) -> Sample {
    let seconds = sound.seconds();
    if seconds > LONGEST_LOOP {
        return sound;
    }
    let own = beat::tempo(&sound).map(|own| beat::closest(own, bpm));
    let Some(beats) = own.and_then(|own| beat::loop_beats(seconds, own)) else { return sound };
    let factor = beats as f64 * 60.0 / bpm / seconds;
    if (factor - 1.0).abs() < 0.002 { sound } else { stretch(&sound, factor) }
}

impl App {
    pub fn start_audio_takes(&mut self) {
        let armed: Vec<TrackId> = self.project().tracks.iter().filter(|t| t.armed && t.takes_in).map(|t| t.id).collect();
        let wanted: Vec<Option<TrackId>> = if armed.is_empty() { vec![None] } else { armed.into_iter().map(Some).collect() };
        for track in wanted {
            match self.capture_of(track) {
                Some(capture) => {
                    capture.arm(true);
                    self.audio_takes.push((track, Recording::default()));
                }
                None => return self.error("There is no sound input to record from"),
            }
        }
    }

    fn capture_of(&mut self, track: Option<TrackId>) -> Option<&mut Capture> {
        match track {
            Some(track) => self.device.track_capture(track.0),
            None => self.capture.as_mut(),
        }
    }

    pub fn read_audio_takes(&mut self) {
        let mut takes = std::mem::take(&mut self.audio_takes);
        for (track, take) in &mut takes {
            if let Some(capture) = self.capture_of(*track) {
                capture.read(take);
            }
        }
        self.audio_takes = takes;
    }

    pub fn finish_audio_takes(&mut self) -> Task<Message> {
        if self.audio_takes.is_empty() {
            return Task::none();
        }
        self.read_audio_takes();
        let (region, punches) = (self.project().loop_region, self.settings.punches);
        let (tempo, folder) = (self.controller.tempo.clone(), self.recordings_folder());
        let mut placed = Vec::new();
        for (track, mut take) in std::mem::take(&mut self.audio_takes) {
            let delay = self.device.round_trip(track.map(|t| t.0));
            if let Some(capture) = self.capture_of(track) {
                capture.arm(false);
                take.remove_delay(delay);
            }
            if take.has_gaps {
                self.error("The recording has gaps: the program could not keep up");
            }
            if take.left.is_empty() {
                continue;
            }
            let known = track.and_then(|id| self.project().track(id));
            let name = known.map_or("take".into(), |t| file_name(&t.name));
            let mut written = Vec::new();
            for take in passes(take, region, punches, &tempo) {
                match write_take(&take, &folder, &name) {
                    Ok(path) => written.push((path, take)),
                    Err(e) => self.error(format!("The recording could not be written: {e}")),
                }
            }
            placed.push((track.unwrap_or(self.project().master().id), written));
        }
        let count = placed.iter().map(|p| p.1.len()).max().unwrap_or(0);
        if count == 0 {
            self.error("Nothing was recorded");
            return Task::none();
        }
        let clips = self.edit("Record sound", |p| placed.into_iter().filter_map(|(track, takes)| add(p, track, takes, &tempo)).collect());
        self.song.selected = clips;
        self.set_song_mode(true);
        if count > 1 {
            self.toast(format!("{count} takes. The last one is heard, the others are muted below it"));
        }
        self.load_samples(Default::default())
    }
}

fn write_take(take: &Recording, folder: &Path, name: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let path = (1..).map(|n| folder.join(format!("{name}-{n:04}.wav"))).find(|p| !p.exists()).ok_or("no free name")?;
    write_all(&path, &take.left, &take.right, take.rate as u32, Depth::Float)?;
    Ok(path)
}

fn add(p: &mut Project, track: TrackId, takes: Vec<(PathBuf, Recording)>, tempo: &TempoMap) -> Option<ClipId> {
    let placed: Vec<(SampleId, Tick, Tick)> = takes
        .into_iter()
        .map(|(path, take)| {
            let start = take.start_quarter * QUARTER;
            let end = tempo.tick_at(tempo.seconds_at(start) + take.left.len() as f64 / take.rate as f64);
            (p.add_sample(path), start.round() as Tick, (end - start).round().max(1.0) as Tick)
        })
        .collect();
    let (from, to) = (placed.iter().map(|t| t.1).min()?, placed.iter().map(|t| t.1 + t.2).max()?);
    let lane = free_lane(p, from, to - from);
    p.add_takes(lane, track, &placed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording(seconds: f64, start: f64) -> Recording {
        let left: Vec<f32> = (0..(seconds * 1000.0) as usize).map(|i| i as f32).collect();
        Recording { right: left.clone(), left, rate: 1000.0, start_quarter: start, has_gaps: false }
    }

    fn shape(list: &[Recording]) -> Vec<(f64, usize, f32)> {
        list.iter().map(|r| (r.start_quarter, r.left.len(), r.left[0])).collect()
    }

    #[test]
    fn a_recording_is_cut_at_every_turn_of_the_loop() {
        let tempo = TempoMap::constant(120.0);
        let region = Some((3840, 7680));
        let list = passes(recording(7.0, 2.0), region, false, &tempo);
        assert_eq!(shape(&list), [(2.0, 3000, 0.0), (4.0, 2000, 3000.0), (4.0, 2000, 5000.0)]);
        let list = passes(recording(5.1, 2.0), region, false, &tempo);
        assert_eq!(list.len(), 2, "a rest of a tenth of a second is no take");
        assert_eq!(passes(recording(0.1, 4.0), region, false, &tempo).len(), 1);
        assert_eq!(shape(&passes(recording(3.0, 9.0), region, false, &tempo)), [(4.0, 2000, 0.0), (4.0, 1000, 2000.0)]);
        assert_eq!(passes(recording(7.0, 2.0), None, false, &tempo).len(), 1);
        assert_eq!(passes(recording(7.0, 0.0), Some((0, 10)), false, &tempo).len(), 1);
    }

    #[test]
    fn punching_keeps_only_what_lies_inside_the_loop() {
        let tempo = TempoMap::constant(120.0);
        let region = Some((3840, 7680));
        assert_eq!(shape(&passes(recording(9.0, 0.0), region, true, &tempo)), [(4.0, 2000, 2000.0)]);
        assert_eq!(shape(&passes(recording(1.0, 5.0), region, true, &tempo)), [(5.0, 1000, 0.0)]);
        assert!(passes(recording(1.0, 0.0), region, true, &tempo).is_empty());
        assert!(passes(recording(1.0, 9.0), region, true, &tempo).is_empty());
    }

    #[test]
    fn a_loop_is_heard_at_the_tempo_of_the_song() {
        let rate = 44_100.0;
        let mut left = vec![0.0f32; (rate * 4.0 * 60.0 / 100.0) as usize * 2];
        for hit in 0..8 {
            let at = (hit as f32 * rate * 0.6) as usize;
            (0..4000).for_each(|i| left[at + i] = (i as f32 * 0.03).sin() * (1.0 - i as f32 / 4000.0));
        }
        let sound = Sample { left, right: None, rate, ..Default::default() };
        let seconds = in_tempo(sound.clone(), 120.0).seconds();
        assert!((seconds - 4.0).abs() < 0.02, "{seconds}");
        let hit = Sample { left: sound.left[..8000].to_vec(), ..sound };
        assert_eq!(in_tempo(hit.clone(), 120.0).seconds(), hit.seconds());
    }
}
