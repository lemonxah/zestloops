use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::Task;
use zeststepper_audio::wav::{Depth, WavFile};
use zeststepper_engine::render::{Settings, render};
use zeststepper_engine::{PlayMode, SampleBank};
use zeststepper_model::{ClipId, ClipSource, EffectSlot, ParamOwner, Project, SlotId, TrackId};

use crate::app::App;
use crate::edit::{free_lane, sample_ticks};
use crate::files::blocking;
use crate::message::Message;

const TAIL: f32 = 8.0;

pub fn alone(project: &Project, id: ClipId) -> Option<Project> {
    let mut alone = project.clone();
    let mut clip = *project.clips.iter().find(|c| c.id == id)?;
    clip.mute = false;
    let is_its = |s: &EffectSlot| matches!(clip.source, ClipSource::Pattern(p) if s.only_in.contains(&p));
    let master_slots: Vec<SlotId> = project.master().slots.iter().filter(|s| !is_its(s)).map(|s| s.id).collect();
    let on_master = |owner: ParamOwner| match owner {
        ParamOwner::Track(track) => track == project.master().id,
        ParamOwner::Slot(slot) => master_slots.contains(&slot),
        _ => false,
    };
    let heard = |lane| project.is_lane_heard(lane);
    let moves = project.clips.iter().filter(|c| match c.source {
        ClipSource::Automation(a) => {
            let target = project.automation(a).map(|a| a.target.owner);
            !c.mute && heard(c.lane) && c.start < clip.end() && target.is_some_and(|owner| !on_master(owner))
        }
        _ => false,
    });
    let cut = |c: &zeststepper_model::Clip| zeststepper_model::Clip { length: c.length.min(clip.end() - c.start), ..*c };
    alone.clips = moves.map(cut).chain([clip]).collect();
    alone.lanes.iter_mut().for_each(|l| l.mute = false);
    alone.loop_region = None;
    let master = alone.tracks.first_mut()?;
    (master.volume, master.pan, master.width, master.mute, master.invert) = (1.0, 0.0, 1.0, false, false);
    master.slots.retain(is_its);
    alone.channels.iter_mut().for_each(|c| c.solo = false);
    alone.tracks.iter_mut().for_each(|t| t.solo = false);
    Some(alone)
}

fn free_path(folder: &Path, name: &str) -> Option<PathBuf> {
    let safe: String = name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    (1..10_000).map(|n| folder.join(format!("{safe} {n:03}.wav"))).find(|p| !p.exists())
}

struct Sound {
    project: Project,
    track: Option<TrackId>,
    start: f64,
    rate: f32,
}

fn write(sound: Sound, samples: &SampleBank, folder: &Path, name: &str) -> Result<(PathBuf, f64), String> {
    let Sound { project, track, start, rate } = sound;
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let path = free_path(folder, name).ok_or("no free name")?;
    let mut file = WavFile::create(&path, rate as u32, Depth::Float)?;
    let settings = Settings { rate, mode: PlayMode::Song, start, longest_tail: TAIL, stems: track.into_iter().collect() };
    let mut frames = 0usize;
    let done = render(&Arc::new(project), samples, &settings, zeststepper_link::host_program(), &mut |_| true, &mut |out| {
        if out.track != track {
            return Ok(());
        }
        frames += out.left.len();
        file.write(out.left, out.right)
    });
    match done.and_then(|()| file.finish()) {
        Ok(()) => Ok((path, frames as f64 / rate as f64)),
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            Err(e)
        }
    }
}

pub fn write_sample(sample: &zeststepper_dsp::Sample, folder: &Path, name: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let path = free_path(folder, name).ok_or("no free name")?;
    let right = sample.right.as_deref().unwrap_or(&sample.left);
    zeststepper_audio::wav::write_all(&path, &sample.left, right, sample.rate as u32, Depth::Float)?;
    Ok(path)
}

impl App {
    pub fn bounce(&mut self, id: ClipId) -> Task<Message> {
        self.save_plugin_states();
        let project = self.project();
        let Some(clip) = project.clips.iter().find(|c| c.id == id).copied() else { return Task::none() };
        let Some(alone) = alone(project, id) else { return Task::none() };
        let name = self.source_name(clip.source).0;
        let folder = self.recordings_folder();
        let (samples, rate) = (self.samples.bank.clone(), self.controller.rate());
        self.toast(format!("Rendering {name}"));
        let sound = Sound { project: alone, track: None, start: clip.start as f64, rate };
        let work = move || write(sound, &samples, &folder, &name);
        Task::perform(blocking(work), move |result| Message::Bounced(id, result))
    }

    pub fn render_track(&mut self, id: TrackId, freeze: bool) -> Task<Message> {
        if self.project().song_length() == 0 {
            self.error("There is nothing to render: the song has no clips");
            return Task::none();
        }
        self.save_plugin_states();
        let project = self.project();
        let Some(alone) = project.for_freezing(id) else {
            self.error("Other tracks play into this one, so it cannot be rendered on its own. Render those tracks instead.");
            return Task::none();
        };
        let name = project.track(id).map(|t| t.name.clone()).unwrap_or_default();
        let folder = self.recordings_folder();
        let (samples, rate) = (self.samples.bank.clone(), self.controller.rate());
        self.toast(format!("Rendering {name}"));
        let sound = Sound { project: alone, track: Some(id), start: 0.0, rate };
        let work = move || write(sound, &samples, &folder, &name);
        Task::perform(blocking(work), move |result| Message::RenderedTrack(id, freeze, result))
    }

    pub fn rendered_track(&mut self, id: TrackId, freeze: bool, result: Result<(PathBuf, f64), String>) -> Task<Message> {
        let (path, seconds) = match result {
            Ok(done) => done,
            Err(e) => {
                self.error(format!("The track was not rendered: {e}"));
                return Task::none();
            }
        };
        if freeze {
            self.edit("Freeze", |p| {
                let sample = p.add_sample(path);
                p.freeze(id, Some(sample));
            });
        } else {
            let new = self.edit("Render to audio", |p| {
                let sample = p.add_sample(path);
                let length = sample_ticks(seconds, p.bpm);
                p.replace_with_audio(id, sample, length)
            });
            self.track = new.unwrap_or(self.track);
        }
        self.load_samples(Default::default())
    }

    pub fn bounced(&mut self, id: ClipId, result: Result<(PathBuf, f64), String>) -> Task<Message> {
        let (path, seconds) = match result {
            Ok(done) => done,
            Err(e) => {
                self.error(format!("The clip was not rendered: {e}"));
                return Task::none();
            }
        };
        let new = self.edit("Render to audio", |p| {
            let clip = p.clip_mut(id).map(|clip| {
                clip.mute = true;
                *clip
            })?;
            let sample = p.add_sample(path);
            let length = sample_ticks(seconds, p.bpm);
            let lane = free_lane(p, clip.start, length);
            let master = p.master().id;
            Some(p.add_clip(lane, clip.start, length, ClipSource::audio(sample, master)))
        });
        self.song.selected = new.into_iter().collect();
        self.load_samples(Default::default())
    }
}
