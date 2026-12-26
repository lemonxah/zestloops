use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use iced::Task;
use iced_runtime::Action;
use iced_runtime::task::into_stream;
use zeststepper::app::{App, Options};
use zeststepper::drag::{DragAct, Load, Spot};
use zeststepper::message::{BrowserAct, DeviceChoice, EditorAct, ExportAct, Keep, Level, Message, Naming, NotesAct, Page, PresetChoice, SettingsAct, SongAct, What};
use zeststepper::pads::{How, PadAct};
use zeststepper::params;
use zeststepper::record::Begins;
use zeststepper_audio::{Format, sample_file};
use zeststepper_audio::wav::{Depth, write_all};
use zeststepper_model::{ClipSource, Device, ParamOwner};

struct Runner {
    app: App,
    runtime: tokio::runtime::Runtime,
    folder: PathBuf,
}

impl Runner {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("zeststepper-files-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let app = App::boot(Options { silent: true, isolated: true, open: None }).0;
        Self { app, runtime: tokio::runtime::Runtime::new().unwrap(), folder }
    }

    fn send(&mut self, message: Message) {
        let task = self.app.update(message);
        self.finish(task);
    }

    fn finish(&mut self, task: Task<Message>) {
        let Some(mut stream) = into_stream(task) else { return };
        while let Some(action) = self.runtime.block_on(stream.next()) {
            if let Action::Output(message) = action {
                self.send(message);
            }
        }
    }

    fn sample(&self, name: &str, seconds: f32) -> PathBuf {
        let path = self.folder.join(name);
        let tone: Vec<f32> = (0..(seconds * 44_100.0) as usize).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        write_all(&path, &tone, &tone, 44_100, Depth::Sixteen).unwrap();
        path
    }

    fn errors(&self) -> Vec<&str> {
        self.app.toasts.iter().filter(|t| t.is_error).map(|t| t.text.as_str()).collect()
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn read(path: &Path) -> sample_file::Decoded {
    sample_file::load(path).unwrap()
}

#[test]
fn a_project_with_samples_is_saved_and_opened_again() {
    let mut runner = Runner::new("save");
    let sample = runner.sample("tone.wav", 0.5);
    runner.send(Message::Browser(BrowserAct::AddSample(sample.clone())));
    let channel = runner.app.channel.unwrap();
    runner.send(Message::Step(channel, 0, true));
    runner.send(Message::StepsDone);
    runner.send(Message::Browser(BrowserAct::PlaceSample(sample.clone())));
    assert_eq!(runner.app.project().samples.len(), 1);
    let clip = runner.app.project().clips[0];
    assert!(matches!(clip.source, ClipSource::Audio { .. }) && clip.length == 960, "{clip:?}");
    let path = runner.folder.join("song.zeststep");
    assert!(runner.app.history.is_changed());
    runner.send(Message::SaveTo(Some(path.clone())));
    assert!(!runner.app.history.is_changed() && path.is_file(), "{:?}", runner.errors());
    let saved = runner.app.project().clone();
    std::fs::remove_file(sample).unwrap();
    runner.send(Message::New);
    assert!(runner.app.project().samples.is_empty());
    runner.send(Message::OpenPath(path.clone()));
    assert_eq!(runner.app.project().channels, saved.channels);
    assert_eq!(runner.app.project().clips, saved.clips);
    assert_eq!(runner.app.path.as_ref(), Some(&path));
    assert_eq!(runner.app.samples.bank.len(), 1, "the sound is inside the project: {:?}", runner.errors());
    assert!(runner.errors().is_empty(), "{:?}", runner.errors());
}

#[test]
fn saved_names_keep_their_dots() {
    let named = |name: &str| zeststepper::files::with_ending(name.into(), "zeststep");
    assert_eq!(named("/a/Track v1.2"), PathBuf::from("/a/Track v1.2.zeststep"));
    assert_eq!(named("/a/Song.zeststep"), PathBuf::from("/a/Song.zeststep"));
    assert_eq!(named("/a/Song.ZESTSTEP"), PathBuf::from("/a/Song.ZESTSTEP"));
}

#[test]
fn unsaved_work_is_not_thrown_away_without_asking() {
    let mut runner = Runner::new("unsaved");
    runner.send(Message::AddPattern);
    let count = runner.app.project().patterns.len();
    runner.send(Message::New);
    assert!(runner.app.dialog.is_some());
    assert_eq!(runner.app.project().patterns.len(), count);
    runner.app.path = Some(runner.folder.join("kept.zeststep"));
    runner.send(Message::SaveThen(zeststepper::message::After::New));
    assert_eq!(runner.app.project().patterns.len(), 1);
    assert!(runner.folder.join("kept.zeststep").is_file());
    runner.send(Message::AddPattern);
    let kept = runner.folder.join("kept.zeststep");
    runner.send(Message::OpenPath(kept.clone()));
    assert!(runner.app.dialog.is_some() && runner.app.project().patterns.len() == 2);
    runner.send(Message::Discard(zeststepper::message::After::Open(kept)));
    assert!(runner.app.dialog.is_none() && runner.app.project().patterns.len() == count);
    runner.send(Message::OpenPath(runner.folder.join("missing.zeststep")));
    assert_eq!(runner.errors().len(), 1);
}

#[test]
fn the_song_and_its_tracks_are_exported() {
    let mut runner = Runner::new("export");
    let channels: Vec<_> = runner.app.project().channels.iter().map(|c| c.id).collect();
    runner.send(Message::FillSteps(channels[0], 4));
    let lane = runner.app.project().lanes[0].id;
    for bar in 0..2 {
        runner.send(Message::Song(SongAct::Add { lane, start: bar * 3840 }));
    }
    runner.send(Message::ShowExport);
    runner.send(Message::Export(ExportAct::Stems(true)));
    let path = runner.folder.join("mix.wav");
    runner.send(Message::Export(ExportAct::To(Some(path.clone()))));
    assert!(runner.errors().is_empty(), "{:?}", runner.errors());
    let mix = read(&path);
    let seconds = mix.left.len() as f32 / mix.rate;
    assert!((4.0..30.0).contains(&seconds), "{seconds} s");
    let peak = mix.left.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    assert!(peak > 0.05 && peak <= 1.0, "peak {peak}");
    let kick = read(&runner.folder.join("mix - 01 Kick.wav"));
    let snare = read(&runner.folder.join("mix - 02 Snare.wav"));
    assert_eq!(kick.left.len(), mix.left.len());
    assert!(kick.left.iter().any(|x| x.abs() > 0.05) && snare.left.iter().all(|x| x.abs() < 1e-4));
    assert!(!runner.folder.join("mix.wav.part").exists());
}

#[test]
fn midi_goes_out_and_comes_back() {
    let mut runner = Runner::new("midi");
    let channels: Vec<_> = runner.app.project().channels.iter().map(|c| c.id).collect();
    runner.send(Message::FillSteps(channels[0], 4));
    runner.send(Message::FillSteps(channels[3], 2));
    let path = runner.folder.join("beat.mid");
    runner.send(Message::ExportMidiTo(Some(path.clone())));
    let before = runner.app.project().channels.len();
    runner.send(Message::Dropped(path));
    assert_eq!(runner.app.project().channels.len(), before + 2, "{:?}", runner.errors());
    let new = &runner.app.project().channels[before..];
    let counts: Vec<_> = new.iter().map(|c| runner.app.current_pattern().notes_of(c.id).len()).collect();
    assert_eq!(counts, [4, 8]);
    assert!(new.iter().all(|c| matches!(c.device, Device::BuiltIn { .. })));
}

#[test]
fn a_recorded_performance_becomes_notes() {
    let mut runner = Runner::new("record");
    runner.app.settings.begins = Begins::Now;
    let synth = runner.app.project().channels[4].id;
    runner.send(Message::Channel(synth));
    runner.send(Message::Record);
    runner.send(Message::Play);
    let wait = |runner: &mut Runner, ticks: usize| {
        for _ in 0..ticks {
            std::thread::sleep(Duration::from_millis(10));
            runner.send(Message::Tick);
        }
    };
    wait(&mut runner, 10);
    runner.app.controller.note_on(synth, 64, 0.7);
    wait(&mut runner, 20);
    runner.app.controller.note_off(synth, 64);
    wait(&mut runner, 10);
    runner.send(Message::Play);
    wait(&mut runner, 3);
    let notes = runner.app.current_pattern().notes_of(synth).to_vec();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].key, 64);
    runner.send(Message::Undo);
    assert!(runner.app.current_pattern().notes_of(synth).is_empty());
}

#[test]
fn recording_over_a_loop_gives_takes() {
    let mut runner = Runner::new("takes");
    runner.send(Message::Song(SongAct::Loop(Some((3840, 7680)))));
    let rate = 44_100.0f32;
    let take = |seconds: f32| {
        let left: Vec<f32> = (0..(seconds * rate) as usize).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        zeststepper_audio::Recording { right: left.clone(), left, rate, start_quarter: 4.0, has_gaps: false }
    };
    let bpm = runner.app.project().bpm as f32;
    let bar = 4.0 * 60.0 / bpm;
    runner.app.audio_takes = vec![(None, take(bar * 2.5))];
    let task = runner.app.finish_audio_takes();
    runner.finish(task);
    let clips = runner.app.project().clips.clone();
    let shape: Vec<_> = clips.iter().map(|c| (c.start, c.length, c.mute)).collect();
    assert_eq!(shape, [(3840, 3840, true), (3840, 3840, true), (3840, 1920, false)]);
    assert_eq!(runner.app.samples.bank.len(), 3, "{:?}", runner.errors());
    let part = clips[0].id;
    runner.send(Message::Song(SongAct::HearTake(part)));
    let heard: Vec<_> = runner.app.project().clips.iter().map(|c| c.mute).collect();
    assert_eq!(heard, [false, true, true]);
    runner.send(Message::Undo);
    runner.send(Message::Undo);
    assert!(runner.app.project().clips.is_empty());

    runner.app.settings.punches = true;
    let vocals = runner.app.project().tracks[1].id;
    let long = || zeststepper_audio::Recording { start_quarter: 2.0, ..take(bar * 4.0) };
    runner.app.audio_takes = vec![(Some(vocals), long())];
    let task = runner.app.finish_audio_takes();
    runner.finish(task);
    let shape: Vec<_> = runner.app.project().clips.iter().map(|c| (c.start, c.length, c.mute)).collect();
    assert_eq!(shape, [(3840, 3840, false)]);
    let track_of = |c: &zeststepper_model::Clip| if let ClipSource::Audio { track, .. } = c.source { Some(track) } else { None };
    assert_eq!(track_of(&runner.app.project().clips[0]), Some(vocals));

    runner.send(Message::Undo);
    let master = runner.app.project().master().id;
    runner.app.audio_takes = vec![(Some(vocals), long()), (None, long())];
    let task = runner.app.finish_audio_takes();
    runner.finish(task);
    let clips = runner.app.project().clips.clone();
    assert_eq!(clips.iter().map(track_of).collect::<Vec<_>>(), [Some(vocals), Some(master)]);
    assert_ne!(clips[0].lane, clips[1].lane);
    runner.send(Message::Undo);
    assert!(runner.app.project().clips.is_empty(), "one step takes all of them back");
}

#[test]
fn loops_are_heard_at_the_tempo_of_the_song() {
    let mut runner = Runner::new("tempo-preview");
    let path = runner.sample("tone.wav", 1.0);
    runner.send(Message::Browser(BrowserAct::Preview(path)));
    runner.send(Message::Browser(BrowserAct::InTempo));
    assert!(runner.app.settings.previews_in_tempo && runner.errors().is_empty());
}

#[test]
fn a_clip_is_stretched_to_the_beat_and_stays_in_time() {
    let mut runner = Runner::new("stretch");
    let sample = runner.sample("loop.wav", 1.8);
    runner.send(Message::Browser(BrowserAct::PlaceSample(sample)));
    let clip = runner.app.project().clips[0];
    runner.send(Message::Song(SongAct::Open(clip.id)));
    assert_eq!(runner.app.sound_clip, Some(clip.id));
    let set = |name: &str, value: f32| Message::ParamOnce(params::target(ParamOwner::Clip(clip.id), name), value);
    runner.send(set("beats", 4.0));
    runner.send(set("pitch", 3.0));
    runner.send(set("fade_out", 1.0));
    assert_eq!(runner.app.project().clips[0].length, 3840);
    assert_eq!(runner.app.song.brush, runner.app.project().clips[0].source);
    assert!(runner.app.brushes().iter().any(|b| b.0 == runner.app.song.brush));
    runner.send(Message::Tick);
    assert!(runner.app.stretching.is_empty());
    let project = runner.app.project().clone();
    assert!(runner.app.samples.bank.missing(&project).is_empty());
    assert_eq!(runner.app.samples.bank.needed(&project).len(), 1);
    runner.send(Message::ParamOnce(params::target(ParamOwner::Project, "tempo"), 90.0));
    runner.send(Message::Tick);
    let project = runner.app.project().clone();
    assert!(runner.app.samples.bank.missing(&project).is_empty());
    let out = runner.folder.join("out.wav");
    runner.send(Message::ShowExport);
    runner.send(Message::Export(ExportAct::To(Some(out.clone()))));
    let sound = read(&out);
    let at = |seconds: f32| {
        let from = (seconds * sound.rate) as usize;
        sound.left[from..from + 2000].iter().fold(0.0f32, |a, x| a.max(x.abs()))
    };
    assert!(at(1.8) > 0.4 && (0.1..0.4).contains(&at(2.3)) && at(2.62) < 0.05, "{} {} {}", at(1.8), at(2.3), at(2.62));
    runner.send(Message::Song(SongAct::Remove(clip.id)));
    assert_eq!(runner.app.sound_clip, None);
    assert!(runner.errors().is_empty(), "{:?}", runner.errors());
}

#[test]
fn moved_controls_are_recorded_into_the_song() {
    let mut runner = Runner::new("motion");
    let track = runner.app.project().tracks[1].id;
    let volume = params::track(track, "volume");
    let lane = runner.app.project().lanes[0].id;
    runner.send(Message::Song(SongAct::Add { lane, start: 0 }));
    runner.send(Message::Song(SongAct::Done));
    runner.app.settings.begins = Begins::Now;
    runner.send(Message::Record);
    runner.send(Message::Play);
    for i in 0..30 {
        std::thread::sleep(Duration::from_millis(12));
        runner.send(Message::Param(volume.clone(), 1.0 - i as f32 * 0.02));
        runner.send(Message::Tick);
    }
    runner.send(Message::ParamDone);
    let project = runner.app.project();
    assert_eq!((project.automations.len(), project.clips.len()), (1, 2));
    let points = &project.automations[0].points;
    assert!(points.len() >= 2 && points.last().unwrap().value < 0.45, "{points:?}");
    assert_eq!(project.track(track).unwrap().volume, 1.0);
    runner.send(Message::Play);
    runner.send(Message::Undo);
    assert!(runner.app.project().automations.is_empty());
    assert_eq!(runner.app.project().track(track).unwrap().volume, 1.0);
}

#[test]
fn a_midi_knob_is_linked_and_saved_with_the_project() {
    let mut runner = Runner::new("learn");
    let swing = params::track(runner.app.project().tracks[2].id, "pan");
    runner.send(Message::Learn(swing.clone()));
    runner.app.midi_controls(vec![[0xb1, 21, 127]]);
    assert!(runner.app.learning.is_none());
    assert_eq!(runner.app.project().tracks[2].pan, 1.0);
    runner.app.midi_controls(vec![[0xb1, 21, 0], [0xb0, 21, 127]]);
    assert_eq!(runner.app.project().tracks[2].pan, -1.0);
    runner.send(Message::LearnGlobal(Some("master")));
    runner.app.midi_controls(vec![[0xb0, 7, 64]]);
    runner.app.midi_controls(vec![[0xb0, 7, 0]]);
    assert_eq!(runner.app.project().master().volume, 0.0);
    runner.send(Message::LearnGlobal(Some("play")));
    runner.app.midi_controls(vec![[0xb0, 8, 127]]);
    assert!(matches!(runner.app.midi_controls(vec![[0xb0, 8, 127]])[..], [Message::Play]));
    assert!(runner.app.midi_controls(vec![[0xb0, 8, 0]]).is_empty());
    runner.send(Message::Song(SongAct::AddMarker));
    let path = runner.folder.join("links.zeststep");
    runner.send(Message::SaveTo(Some(path.clone())));
    runner.send(Message::New);
    assert!(runner.app.project().controls.is_empty());
    runner.send(Message::OpenPath(path));
    assert_eq!((runner.app.project().controls.len(), runner.app.project().markers.len()), (1, 1));
    runner.send(Message::Unlink(swing));
    assert!(runner.app.project().controls.is_empty());
    assert_eq!(runner.app.settings.links.len(), 2);
    runner.send(Message::UnlinkGlobal("play"));
    assert_eq!(runner.app.settings.links.len(), 1);
}

#[test]
fn a_clip_rendered_to_audio_sounds_the_same() {
    let mut runner = Runner::new("bounce");
    let channel = runner.app.project().channels[0].id;
    let track = runner.app.project().channel(channel).unwrap().track;
    let master = runner.app.project().master().id;
    runner.send(Message::FillSteps(channel, 4));
    runner.send(Message::Effect(track, DeviceChoice::BuiltIn("distortion")));
    runner.send(Message::Effect(master, DeviceChoice::BuiltIn("gain")));
    let slot = runner.app.slot.unwrap();
    runner.send(Message::ParamOnce(params::slot(slot, "gain"), -9.0));
    let lane = runner.app.project().lanes[0].id;
    runner.send(Message::Song(SongAct::Add { lane, start: 3840 }));
    runner.send(Message::Song(SongAct::Done));
    let clip = runner.app.project().clips[0];
    let export = |runner: &mut Runner, name: &str| {
        let out = runner.folder.join(name);
        runner.send(Message::ShowExport);
        runner.send(Message::Export(ExportAct::What(What::Song)));
        runner.send(Message::Export(ExportAct::To(Some(out.clone()))));
        read(&out).left
    };
    let before = export(&mut runner, "before.wav");
    runner.send(Message::Bounce(clip.id));
    let clips = runner.app.project().clips.clone();
    assert_eq!(clips.len(), 2, "{:?}", runner.errors());
    assert!(clips[0].mute && !clips[1].mute && clips[1].start == 3840);
    assert!(matches!(clips[1].source, ClipSource::Audio { track, .. } if track == master));
    let after = export(&mut runner, "after.wav");
    let peak = |data: &[f32]| data.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    assert!(peak(&before) > 0.05 && peak(&before[..90_000]) == 0.0);
    let worst = before.iter().zip(&after).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(worst < 0.004, "{worst} of {}", peak(&before));
    runner.send(Message::Undo);
    assert_eq!(runner.app.project().clips, [clip]);
}

#[test]
fn a_soundfont_is_added_changed_and_saved() {
    let mut runner = Runner::new("font");
    let font = runner.folder.join("Tones.sf2");
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/../dsp/tests/tone.sf2"), &font).unwrap();
    runner.send(Message::Dropped(font));
    let channel = runner.app.channel.unwrap();
    let id = runner.app.project().samples[0].id;
    let kind = |runner: &Runner| match &runner.app.project().channel(channel).unwrap().device {
        Device::BuiltIn { kind, sample, .. } => (kind.clone(), *sample),
        _ => unreachable!(),
    };
    assert_eq!(kind(&runner), ("soundfont".into(), Some(id)));
    assert_eq!(runner.app.samples.bank[&id].font.as_ref().unwrap().sounds.len(), 2);
    runner.send(Message::Notes(NotesAct::Audition(Some(69))));
    runner.send(Message::Instrument(Some(channel), DeviceChoice::BuiltIn("fm")));
    assert_eq!(kind(&runner), ("fm".into(), None));
    runner.send(Message::Undo);
    runner.send(Message::ParamOnce(params::target(ParamOwner::Channel(channel), "sound"), 1.0));
    let path = runner.folder.join("song.zeststep");
    runner.send(Message::SaveTo(Some(path.clone())));
    std::fs::remove_file(runner.folder.join("Tones.sf2")).unwrap();
    runner.send(Message::OpenPath(path));
    assert!(runner.errors().is_empty(), "{:?}", runner.errors());
    assert!(runner.app.samples.bank[&id].font.is_some());
}

#[test]
fn knobs_follow_their_automation() {
    let mut runner = Runner::new("follow");
    let track = runner.app.project().tracks[1].id;
    let volume = params::track(track, "volume");
    runner.send(Message::Automate(volume.clone()));
    let clip = runner.app.project().clips[0];
    let ClipSource::Automation(id) = clip.source else { unreachable!() };
    let point = |tick, value| zeststepper_model::Point { tick, value, curve: Default::default() };
    runner.send(Message::Song(SongAct::Points(id, vec![point(0, 0.25), point(clip.length, 0.25)])));
    runner.send(Message::Song(SongAct::Done));
    let base = runner.app.shown(&volume).unwrap().value;
    assert!(base > 0.5);
    runner.send(Message::SongMode(true));
    runner.send(Message::Play);
    std::thread::sleep(Duration::from_millis(150));
    runner.send(Message::Tick);
    assert_eq!(runner.app.shown(&volume).unwrap().value, 0.25);
    runner.send(Message::Stop);
    std::thread::sleep(Duration::from_millis(100));
    runner.send(Message::Tick);
    assert_eq!(runner.app.shown(&volume).unwrap().value, base);
}

#[test]
fn a_song_is_exported_in_other_formats_and_levels() {
    let mut runner = Runner::new("formats");
    let kick = runner.app.project().channels[0].id;
    runner.send(Message::FillSteps(kick, 4));
    let lane = runner.app.project().lanes[0].id;
    for bar in 0..4 {
        runner.send(Message::Song(SongAct::Add { lane, start: bar * 3840 }));
        runner.send(Message::Song(SongAct::Done));
    }
    runner.send(Message::SongMode(true));
    runner.send(Message::Song(SongAct::Loop(Some((3840, 7680)))));
    let mut write = |name: &str, what: What, format: Format, level: Level| {
        let out = runner.folder.join(name);
        runner.send(Message::ShowExport);
        for act in [ExportAct::What(what), ExportAct::Format(format), ExportAct::Level(level), ExportAct::To(Some(out.clone()))] {
            runner.send(Message::Export(act));
        }
        assert!(runner.errors().is_empty(), "{:?}", runner.errors());
        read(&out)
    };
    let peak = |data: &[f32]| data.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    let whole = write("whole.flac", What::Song, Format::FlacTwentyFour, Level::Peak);
    assert!((0.8..0.9).contains(&peak(&whole.left)), "{}", peak(&whole.left));
    let part = write("part.wav", What::Loop, Format::Wav(Depth::Float), Level::Loudness(-23));
    assert!(whole.left.len() > part.left.len() * 2 && part.left.len() > 90_000, "{} {}", whole.left.len(), part.left.len());
    let mut loudness = zeststepper_dsp::analysis::Loudness::new(part.rate);
    let right = part.right.as_ref().unwrap_or(&part.left);
    part.left.iter().zip(right).for_each(|(l, r)| loudness.push(*l, *r));
    assert!((loudness.reading().whole + 23.0).abs() < 0.3, "{:?}", loudness.reading());
    let hidden = std::fs::read_dir(&runner.folder).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with('.'));
    assert_eq!(hidden.count(), 0);
}

#[test]
fn templates_versions_and_track_presets() {
    let mut runner = Runner::new("templates");
    let track = runner.app.project().tracks[1].id;
    runner.send(Message::Effect(track, DeviceChoice::BuiltIn("reverb")));
    runner.send(Message::ParamOnce(params::track(track, "volume"), 0.6));
    for what in [Naming::TrackPreset(track), Naming::Template] {
        runner.send(Message::Rename(what));
        runner.send(Message::Text("Wet kick".into()));
        runner.send(Message::Submit);
    }
    let other = runner.app.project().tracks[2].id;
    runner.send(Message::TrackPreset(other, "Wet kick".into()));
    let applied = runner.app.project().track(other).unwrap().clone();
    assert_eq!((applied.slots.len(), applied.volume), (1, 0.6));
    assert_ne!(applied.slots[0].id, runner.app.project().track(track).unwrap().slots[0].id);
    runner.send(Message::RemoveTrackPreset("Wet kick".into()));
    runner.send(Message::CloneTrack(other));
    let copy = runner.app.project().tracks.last().unwrap();
    assert!(copy.name.ends_with("copy") && copy.slots.len() == 1 && copy.sends == applied.sends);
    let song = runner.folder.join("song.zeststep");
    runner.send(Message::SaveTo(Some(song.clone())));
    let count = runner.app.project().tracks.len();
    runner.send(Message::RemoveTrack(other));
    runner.send(Message::Save);
    assert_eq!(runner.app.versions().len(), 1);
    let version = runner.app.versions()[0].1.clone();
    runner.send(Message::OpenVersion(version));
    assert_eq!((runner.app.project().tracks.len(), runner.app.path.clone()), (count, None));
    let template = runner.app.templates()[0].clone();
    runner.send(Message::NewFrom(template.clone()));
    assert_eq!(runner.app.project().tracks[1].slots.len(), 1);
    assert!(runner.app.path.is_none() && !runner.app.history.is_changed());
    runner.send(Message::RemoveTemplate(template));
    assert!(runner.app.templates().is_empty() && runner.errors().is_empty(), "{:?}", runner.errors());
}

#[test]
fn a_sound_is_separated_by_another_program() {
    use std::os::unix::fs::PermissionsExt;
    let mut runner = Runner::new("stems");
    let path = runner.sample("loop", 1.0);
    let master = runner.app.project().master().id;
    let task = runner.app.place_sample(path, Some(960.0), None);
    runner.finish(task);
    let clip = runner.app.project().clips[0];
    let program = runner.folder.join("fake");
    let script = "#!/bin/sh\nfor part in drums bass vocals other; do mkdir -p \"$3/model/sound-0001\"; cp \"$4\" \"$3/model/sound-0001/$part.wav\"; done\n";
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let task = runner.app.separate_with(clip.id, program);
    runner.finish(task);
    assert_eq!(runner.errors(), Vec::<String>::new());
    let project = runner.app.project();
    assert_eq!(project.clips.len(), 5);
    assert!(project.clips[0].mute);
    let names: Vec<_> = project.clips[1..].iter().map(|c| project.lanes.iter().find(|l| l.id == c.lane).unwrap().name.as_str()).collect();
    assert_eq!(names, ["Drums", "Bass", "Vocals", "Rest"]);
    assert!(project.clips[1..].iter().all(|c| (c.start, c.length, c.mute) == (clip.start, clip.length, false)));
    assert!(project.clips[1..].iter().all(|c| matches!(c.source, ClipSource::Audio { track, .. } if track == master)));
    assert!(project.samples[1..].iter().all(|s| s.path.is_file()));

    let failing = runner.folder.join("failing");
    std::fs::write(&failing, "#!/bin/sh\necho 'out of memory' >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&failing, std::fs::Permissions::from_mode(0o755)).unwrap();
    let task = runner.app.separate_with(clip.id, failing);
    runner.finish(task);
    assert_eq!(runner.errors(), ["demucs failed: out of memory"]);
}

#[test]
fn history_steps_can_be_chosen() {
    let mut runner = Runner::new("history");
    let kick = runner.app.project().channels[0].id;
    for step in 0..4 {
        runner.send(Message::Step(kick, step, true));
        runner.send(Message::StepsDone);
    }
    let steps = |runner: &Runner| runner.app.current_pattern().notes_of(kick).len();
    runner.send(Message::HistoryTo(-3));
    assert_eq!((steps(&runner), runner.app.history.labels().1.len()), (1, 3));
    runner.send(Message::HistoryTo(2));
    assert_eq!(steps(&runner), 3);
}

fn shoot(app: &App, name: &str) {
    let Some(folder) = std::env::var_os("ZESTSTEPPER_SCREENS").map(PathBuf::from) else { return };
    for backend in ["wgpu", "tiny-skia"] {
        let _ = std::fs::remove_file(folder.join(format!("{name}-{backend}.png")));
    }
    let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), app.size, app.view());
    ui.snapshot(&zeststepper::theme::iced_theme()).unwrap().matches_image(folder.join(name)).unwrap();
}

#[test]
fn a_sound_is_changed_and_replaced_everywhere() {
    use zeststepper_dsp::trim::Change;
    let mut runner = Runner::new("editor");
    let path = runner.folder.join("voice.wav");
    let mut phase = 0.0f32;
    let notes = [57.2f32, 59.0, 60.6, 64.0];
    let voice: Vec<f32> = (0..96_000)
        .map(|i| {
            let (note, inside) = (notes[i / 24_000], i % 24_000);
            let wobble = 0.25 * (i as f32 / 48_000.0 * 33.0).sin();
            phase = (phase + 440.0 * 2f32.powf((note + wobble - 69.0) / 12.0) / 48_000.0).fract();
            let edge = (inside.min(24_000 - inside) as f32 / 1500.0).min(1.0);
            let turn = std::f32::consts::TAU * phase;
            (turn.sin() + (turn * 2.0).sin() * 0.6 + (turn * 3.0).sin() * 0.3) * 0.3 * edge
        })
        .collect();
    write_all(&path, &voice, &voice, 48_000, Depth::Float).unwrap();
    let _ = runner.app.update(Message::Resized(iced::window::Id::unique(), iced::Size::new(1500.0, 920.0)));
    runner.send(Message::Browser(BrowserAct::AddSample(path.clone())));
    runner.send(Message::Browser(BrowserAct::PlaceSample(path)));
    let old = runner.app.project().samples[0].id;
    let edit = |runner: &mut Runner, act: EditorAct| runner.send(Message::Editor(act));
    edit(&mut runner, EditorAct::Open(old));
    edit(&mut runner, EditorAct::Select(0, 12_000));
    edit(&mut runner, EditorAct::Change(Change::Delete));
    edit(&mut runner, EditorAct::Select(8000, 30_000));
    edit(&mut runner, EditorAct::Change(Change::FadeIn));
    shoot(&runner.app, "46-editor-wave");
    let length = runner.app.editor.as_ref().unwrap().sound.len();
    assert!(length < 84_001 && length > 83_000);
    edit(&mut runner, EditorAct::Copy);
    edit(&mut runner, EditorAct::Paste);
    assert!(runner.app.editor.as_ref().unwrap().sound.len().abs_diff(length) < 400);
    edit(&mut runner, EditorAct::Undo);
    edit(&mut runner, EditorAct::Undo);
    edit(&mut runner, EditorAct::Undo);
    assert_eq!(runner.app.editor.as_ref().unwrap().sound.len(), 96_000);
    edit(&mut runner, EditorAct::Page(Page::Pitch));
    let found: Vec<f32> = runner.app.editor.as_ref().unwrap().tune.as_ref().unwrap().notes.iter().map(|n| n.key).collect();
    assert!(found.len() == 4 && found.iter().zip(notes).all(|(a, b)| (a - b).abs() < 0.2), "{found:?}");
    edit(&mut runner, EditorAct::Select(0, 0));
    edit(&mut runner, EditorAct::FitScale);
    edit(&mut runner, EditorAct::Tune(3, Some(67.0)));
    edit(&mut runner, EditorAct::Steady(0.5));
    shoot(&runner.app, "47-editor-pitch");
    let channel = runner.app.channel.unwrap();
    edit(&mut runner, EditorAct::WriteNotes);
    let written: Vec<u8> = runner.app.current_pattern().notes[&channel].iter().map(|n| n.key).collect();
    assert_eq!(written, [57, 59, 61, 67]);
    runner.send(Message::CloseDialog);
    assert!(runner.app.dialog.is_some(), "changes are not dropped at once");
    edit(&mut runner, EditorAct::Keep(Keep::Replace));
    assert!(runner.app.dialog.is_none() && runner.app.editor.is_none(), "{:?}", runner.errors());
    let project = runner.app.project();
    let new = project.samples.last().unwrap().id;
    assert_ne!(new, old);
    assert_eq!(project.used_samples(), [new]);
    let sung = zeststepper_dsp::voice::Tune::find(&runner.app.samples.bank[&new]);
    let keys: Vec<f32> = sung.notes.iter().map(|n| n.key.round()).collect();
    assert_eq!(keys, [57.0, 59.0, 61.0, 67.0]);
    runner.send(Message::Undo);
    assert_eq!(runner.app.project().used_samples(), [old]);
    edit(&mut runner, EditorAct::Open(old));
    edit(&mut runner, EditorAct::Split(false));
    edit(&mut runner, EditorAct::Keep(Keep::Song));
    assert_eq!(runner.app.project().clips.len(), 2, "{:?}", runner.errors());
}

#[test]
fn an_sfz_file_plays_and_is_saved_with_its_sounds() {
    use zeststepper_dsp::{Context, NoteOn};
    let mut runner = Runner::new("sfz");
    std::fs::create_dir_all(runner.folder.join("Samples")).unwrap();
    let low = runner.sample("Samples/Low C.wav", 0.4);
    std::fs::rename(runner.sample("Samples/up.wav", 0.4), runner.folder.join("Samples/High.WAV")).unwrap();
    let text = "<control> default_path=samples\\\n<group> loop_mode=loop_continuous ampeg_release=0.05\n\
        <region> sample=low c.wav lokey=c2 hikey=b3 pitch_keycenter=60\n<region> sample=high.wav lokey=c4 hikey=c6 pitch_keycenter=72 volume=-6\n";
    let path = runner.folder.join("Two notes.sfz");
    std::fs::write(&path, text).unwrap();
    runner.send(Message::Browser(BrowserAct::AddSample(path)));
    assert!(runner.errors().is_empty(), "{:?}", runner.errors());
    let id = runner.app.project().samples[0].id;
    assert!(matches!(&runner.app.project().channels.last().unwrap().device, Device::BuiltIn { kind, .. } if kind == "sfz"));
    let play = |sample: &std::sync::Arc<zeststepper_dsp::Sample>, key: f32| {
        let mut player = zeststepper_dsp::create_instrument("sfz", 44_100.0, Some(sample.clone())).unwrap();
        player.note_on(NoteOn { id: 1, key, velocity: 1.0, pan: 0.0, ..Default::default() });
        let (mut left, mut right) = (vec![0.0; 44_100], vec![0.0; 44_100]);
        player.render(&mut left[..30_000], &mut right[..30_000], &Context::default());
        player.note_off(1);
        player.render(&mut left[30_000..], &mut right[30_000..], &Context::default());
        left
    };
    let peak = |s: &[f32]| s.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    let turns = |s: &[f32]| s.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32;
    let sample = runner.app.samples.bank[&id].clone();
    let (loud, high, none) = (play(&sample, 55.0), play(&sample, 72.0), play(&sample, 100.0));
    assert!(peak(&loud[25_000..30_000]) > 0.2, "the sound repeats while the key is held");
    assert!(peak(&loud[40_000..]) < 1e-3 && peak(&none) == 0.0);
    assert!((peak(&high) / peak(&loud) - 0.5).abs() < 0.05);
    let lower = turns(&loud[2000..14_000]) / turns(&high[2000..14_000]);
    assert!((lower - 2f32.powf(-5.0 / 12.0)).abs() < 0.03, "{lower}");
    let song = runner.folder.join("song.zeststep");
    runner.send(Message::SaveTo(Some(song.clone())));
    std::fs::remove_file(low).unwrap();
    std::fs::remove_file(runner.folder.join("Two notes.sfz")).unwrap();
    runner.send(Message::OpenPath(song));
    assert!(runner.errors().is_empty(), "{:?}", runner.errors());
    let again = runner.app.samples.bank[&runner.app.project().samples[0].id].clone();
    assert_eq!(play(&again, 55.0), loud);
    let _ = runner.app.update(Message::Resized(iced::window::Id::unique(), iced::Size::new(1500.0, 920.0)));
    runner.app.dock = zeststepper::message::Dock::Device;
    runner.app.channel = runner.app.project().channels.last().map(|c| c.id);
    shoot(&runner.app, "48-sfz");
}

#[test]
fn a_mixer_track_is_frozen_and_rendered_to_a_clip() {
    let mut runner = Runner::new("freeze");
    let channel = runner.app.project().channels[0].id;
    let track = runner.app.project().tracks[1].id;
    runner.send(Message::RouteChannel(channel, track));
    runner.send(Message::FillSteps(channel, 4));
    runner.send(Message::Effect(track, DeviceChoice::BuiltIn("distortion")));
    runner.send(Message::ParamOnce(params::track(track, "volume"), 0.7));
    runner.send(Message::RenderTrack(track, true));
    assert_eq!(runner.errors().len(), 1, "an empty song cannot be frozen");
    runner.app.toasts.clear();
    let lane = runner.app.project().lanes[0].id;
    runner.send(Message::Song(SongAct::Add { lane, start: 0 }));
    runner.send(Message::Song(SongAct::Done));
    let export = |runner: &mut Runner, name: &str| {
        let out = runner.folder.join(name);
        runner.send(Message::ShowExport);
        runner.send(Message::Export(ExportAct::What(What::Song)));
        runner.send(Message::Export(ExportAct::To(Some(out.clone()))));
        read(&out).left
    };
    let before = export(&mut runner, "before.wav");
    runner.send(Message::RenderTrack(track, true));
    let sample = runner.app.project().track(track).unwrap().frozen.expect("it is frozen");
    let peak = |data: &[f32]| data.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    let frozen = runner.app.samples.bank.get(&sample).cloned().expect("the recording is loaded");
    let loud = peak(&frozen.left) * 0.49;
    assert!((loud - peak(&before)).abs() < 0.02, "{loud} and {}", peak(&before));
    runner.send(Message::Track(track));
    runner.send(Message::Dock(zeststepper::message::Dock::Mixer));
    shoot(&runner.app, "49-frozen");
    runner.send(Message::Unfreeze(track));
    assert!(runner.app.project().track(track).unwrap().frozen.is_none());
    runner.send(Message::RenderTrack(track, false));
    let project = runner.app.project();
    assert!(project.track(track).unwrap().mute && project.clips.len() == 2, "{:?}", runner.errors());
    let after = export(&mut runner, "after.wav");
    let worst = before.iter().zip(&after).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(peak(&before) > 0.05 && worst < 0.004, "{worst} of {}", peak(&before));
}

#[test]
fn a_song_is_exported_as_dawproject_and_opened_again() {
    let mut runner = Runner::new("dawproject");
    let sample = runner.sample("tone.wav", 1.0);
    let channel = runner.app.project().channels[0].id;
    runner.send(Message::FillSteps(channel, 4));
    let lane = runner.app.project().lanes[0].id;
    runner.send(Message::Song(SongAct::Add { lane, start: 0 }));
    runner.send(Message::Song(SongAct::Done));
    runner.send(Message::Browser(BrowserAct::PlaceSample(sample)));
    let path = runner.folder.join("song.dawproject");
    let listen = |runner: &mut Runner, name: &str| {
        let out = runner.folder.join(name);
        runner.send(Message::ShowExport);
        runner.send(Message::Export(ExportAct::What(What::Song)));
        runner.send(Message::Export(ExportAct::To(Some(out.clone()))));
        read(&out).left
    };
    let before = listen(&mut runner, "before.wav");
    runner.send(Message::ExportSongTo(Some(path.clone())));
    assert!(path.is_file() && runner.errors().is_empty(), "{:?}", runner.errors());
    runner.app.history.mark_saved();
    runner.send(Message::OpenPath(path));
    assert!(runner.errors().is_empty(), "{:?}", runner.errors());
    assert!(runner.app.path.is_none() && runner.app.song_mode);
    assert!(runner.app.project().clips.iter().any(|c| matches!(c.source, ClipSource::Audio { .. })));
    let after = listen(&mut runner, "after.wav");
    let peak = before.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    let worst = before.iter().zip(&after).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(peak > 0.1 && worst < 0.004, "{worst} of {peak}");
    shoot(&runner.app, "50-dawproject");
}

#[test]
fn a_script_changes_the_notes_and_can_be_kept() {
    use iced::widget::text_editor::{Action, Edit};
    use zeststepper::message::ScriptAct;
    let mut runner = Runner::new("script");
    let channel = runner.app.project().channels[0].id;
    let pattern = runner.app.pattern;
    runner.send(Message::OpenChannel(channel));
    runner.send(Message::FillSteps(channel, 4));
    let notes = |runner: &Runner| runner.app.project().pattern(pattern).unwrap().notes_of(channel).to_vec();
    let act = |runner: &mut Runner, act: ScriptAct| runner.send(Message::Script(act));
    act(&mut runner, ScriptAct::Open);
    let names: Vec<String> = runner.app.desk.as_ref().unwrap().knobs.iter().map(|k| k.name.clone()).collect();
    assert_eq!(names, ["Notes in a chord", "Scale steps apart"]);
    act(&mut runner, ScriptAct::Run);
    assert_eq!(notes(&runner).len(), 12, "{:?}", runner.app.desk.as_ref().unwrap().outcome);
    act(&mut runner, ScriptAct::Value("Notes in a chord".into(), 2.0));
    act(&mut runner, ScriptAct::Run);
    assert_eq!(notes(&runner).len(), 8, "a second run starts from the same notes");
    shoot(&runner.app, "51-script");
    act(&mut runner, ScriptAct::New);
    act(&mut runner, ScriptAct::Name("Louder: all".into()));
    act(&mut runner, ScriptAct::Edit(Action::SelectAll));
    act(&mut runner, ScriptAct::Edit(Action::Edit(Edit::Paste(std::sync::Arc::new("for n in notes { n.velocity = 1; }".to_string())))));
    act(&mut runner, ScriptAct::Run);
    assert!(notes(&runner).iter().all(|n| n.velocity == 1.0));
    act(&mut runner, ScriptAct::Save);
    assert_eq!(runner.app.own_scripts(), ["Louder_ all"]);
    act(&mut runner, ScriptAct::Choose("Crescendo".into(), false));
    act(&mut runner, ScriptAct::Choose("Louder_ all".into(), true));
    assert!(runner.app.desk.as_ref().unwrap().content.text().contains("velocity = 1"));
    act(&mut runner, ScriptAct::Remove("Louder_ all".into()));
    assert!(runner.app.own_scripts().is_empty() && runner.errors().is_empty(), "{:?}", runner.errors());
}

#[test]
fn patches_are_built_saved_and_carried_to_another_song() {
    use iced::Point;
    use zeststepper::message::{BrowserAct, DeviceChoice, Naming, PatchAct, Popup, PresetChoice};
    use zeststepper_engine::PluginOwner;
    use zeststepper_model::{Device, Patch};
    let mut runner = Runner::new("patch");
    runner.send(Message::Instrument(None, DeviceChoice::Patch(true)));
    let channel = runner.app.channel.unwrap();
    let owner = PluginOwner::Channel(channel);
    let patch = |runner: &Runner| -> Patch {
        let Some(Device::Patch(patch)) = runner.app.current_channel().map(|c| &c.device) else { panic!() };
        patch.clone()
    };
    let add = |runner: &mut Runner, kind, plays| runner.send(Message::Patch(PatchAct::Add(DeviceChoice::BuiltIn(kind), plays)));
    runner.send(Message::Preset(owner, PresetChoice::Factory(1)));
    assert_eq!((patch(&runner).parts.len(), patch(&runner).wires.len()), (4, 4));
    let lead = patch(&runner).parts[1].id;
    runner.send(Message::Patch(PatchAct::Pick(zeststepper::patch_view::Pick::Part(lead))));
    shoot(&runner.app, "52-patch");
    add(&mut runner, "chorus", false);
    let added = patch(&runner).parts[4].clone();
    assert!(patch(&runner).wires.iter().any(|w| w.from == lead && w.to == added.id));
    runner.send(Message::ParamOnce(zeststepper::params::target(zeststepper_model::ParamOwner::Channel(channel), &format!("{}:@mix", added.id)), 0.4));
    assert_eq!(patch(&runner).part(added.id).unwrap().mix.mix, 0.4);
    runner.send(Message::OpenPopup(Popup::AddPart(true), Point::new(900.0, 560.0)));
    shoot(&runner.app, "53-patch-add");
    let path = runner.sample("tone.wav", 0.5);
    runner.send(Message::Patch(PatchAct::Pick(Default::default())));
    runner.send(Message::Browser(BrowserAct::ReplaceSample(path.clone())));
    let sampler = patch(&runner).parts.last().unwrap().clone();
    assert!(sampler.plays && sampler.device.samples().count() == 1);
    runner.send(Message::Rename(Naming::Preset(owner)));
    runner.send(Message::Text("Mine".into()));
    runner.send(Message::Submit);
    let saved = patch(&runner);
    assert_eq!(runner.app.own_presets("instrument patch"), ["Mine"]);
    let project = runner.folder.join("song.zeststep");
    runner.send(Message::SaveTo(Some(project.clone())));
    runner.send(Message::New);
    runner.send(Message::OpenPath(project));
    runner.send(Message::Channel(channel));
    assert_eq!(patch(&runner), saved);
    runner.send(Message::New);
    runner.send(Message::Instrument(None, DeviceChoice::Patch(true)));
    let owner = PluginOwner::Channel(runner.app.channel.unwrap());
    runner.send(Message::Preset(owner, PresetChoice::Own("Mine".into())));
    assert_eq!((patch(&runner).parts.len(), patch(&runner).wires), (saved.parts.len(), saved.wires));
    let id = patch(&runner).parts.last().unwrap().device.samples().next().unwrap();
    assert_eq!(runner.app.project().sample(id).unwrap().path, path);
    assert!(runner.errors().is_empty(), "{:?}", runner.errors());
}

#[test]
fn a_sound_is_dropped_into_the_song_and_fitted_to_its_tempo() {
    let mut runner = Runner::new("tempo");
    let path = runner.folder.join("loop.wav");
    let beat = 44_100 * 60 / 100;
    let hit = |i: usize| (i as f32 * 0.02).sin() * (-((i % beat) as f32) / 900.0).exp() * 0.8;
    let sound: Vec<f32> = (0..beat * 8).map(hit).collect();
    write_all(&path, &sound, &sound, 44_100, Depth::Sixteen).unwrap();
    let place = |tick: f64, row: usize, app: &App| {
        let v = &app.song;
        let x = zeststepper::song::HEAD + ((tick - v.from) * v.scale as f64) as f32;
        iced::Point::new(x, zeststepper::notes::RULER + (row as f32 + 0.5 - v.top) * v.lane_height)
    };
    let bar = runner.app.project().meter.ticks_per_bar();
    let at = place(bar as f64 * 2.1, 3, &runner.app);
    runner.send(Message::Drag(DragAct::Start(Load::Sound(path.clone()), "loop".into())));
    runner.send(Message::Drag(DragAct::End { outside: false }));
    runner.send(Message::Drag(DragAct::Drop(Spot::Song, at)));
    let clip = runner.app.project().clips[0];
    assert_eq!((clip.start, clip.lane), (bar * 2, runner.app.project().lanes[3].id));
    let bpm = runner.app.project().bpm;
    runner.send(Message::FindTempo(clip.id, true));
    let fitted = runner.app.project().clips[0];
    let ClipSource::Audio { sound, .. } = fitted.source else { panic!() };
    assert_eq!((sound.beats, fitted.length, runner.app.project().bpm), (8, 8 * 960, bpm), "{:?}", runner.errors());
    runner.send(Message::FindTempo(clip.id, false));
    assert!((runner.app.project().bpm - 100.0).abs() < 0.01, "{}", runner.app.project().bpm);
    let channel = runner.app.project().channels[1].id;
    runner.send(Message::Drag(DragAct::Start(Load::Sound(path), "loop".into())));
    runner.send(Message::Drag(DragAct::Drop(Spot::Channel(channel), iced::Point::ORIGIN)));
    let channel = runner.app.project().channel(channel).unwrap();
    assert!(channel.name == "loop" && matches!(&channel.device, Device::BuiltIn { sample: Some(_), .. }));
    let quiet = runner.sample("tone.wav", 3.0);
    runner.send(Message::Browser(BrowserAct::PlaceSample(quiet)));
    let id = runner.app.project().clips.last().unwrap().id;
    runner.send(Message::FindTempo(id, true));
    println!("{:?}", runner.errors());
}

#[test]
fn sounds_become_pads_with_layers() {
    let mut runner = Runner::new("pads");
    runner.send(Message::Instrument(None, DeviceChoice::Pads));
    let channel = runner.app.channel.unwrap();
    let patch = |app: &App| match &app.project().channel(channel).unwrap().device {
        Device::Patch(patch) => patch.clone(),
        _ => panic!(),
    };
    assert!(patch(&runner.app).pads && patch(&runner.app).parts.len() == 16);
    let (one, two) = (runner.sample("one.wav", 0.2), runner.sample("two.wav", 0.2));
    runner.send(Message::Drag(DragAct::Start(Load::Sound(one.clone()), "one".into())));
    runner.send(Message::Drag(DragAct::Drop(Spot::Pad(38), iced::Point::ORIGIN)));
    assert_eq!((patch(&runner.app).parts.len(), patch(&runner.app).parts[2].name.as_str()), (16, "one"));
    runner.send(Message::Pads(PadAct::Add(vec![two.clone()], How::Layer(38))));
    runner.send(Message::Pads(PadAct::Add(vec![one, two], How::Next)));
    let now = patch(&runner.app);
    assert_eq!((now.parts.len(), runner.app.pad_bank), (19, 1));
    assert!(now.parts[16].mix.soft == 64.0 && now.parts[17].mix.low == 52.0);
    let names = runner.app.pad_names(&runner.app.project().channel(channel).unwrap().device);
    assert_eq!((names[&38].as_str(), names[&42].as_str(), names[&53].as_str()), ("one", "Closed hat", "two"));
    let path = runner.folder.join("pads.zeststep");
    runner.send(Message::SaveTo(Some(path.clone())));
    let saved = patch(&runner.app);
    runner.send(Message::OpenPath(path));
    assert_eq!(patch(&runner.app), saved);
    runner.send(Message::Channel(channel));
    runner.send(Message::Pads(PadAct::Clear));
    assert!(patch(&runner.app).parts.is_empty() && runner.errors().is_empty(), "{:?}", runner.errors());
}

#[test]
fn a_controller_script_works_the_program() {
    let mut runner = Runner::new("controller");
    let folder = runner.app.controllers_folder();
    std::fs::create_dir_all(&folder).unwrap();
    let code = "fn midi(status, a, b) {
        if a < 8 { set_track(a, \"volume\", b / 127.0); }
        if a == 20 { set_channel(1, \"mute\", true); set_step(0, 3, !is_step(0, 3)); }
        if a == 21 { select_track(2); set(\"track_pan\", 0.0); run(\"mode\"); print(track_name(2)); }
        if a == 22 { oops(); }
    }";
    std::fs::write(folder.join("Mine.rhai"), code).unwrap();
    assert_eq!(runner.app.own_controllers(), ["Mine"]);
    runner.send(Message::Settings(SettingsAct::ControllerScript("Mine".into())));
    let press = |runner: &mut Runner, a: u8, b: u8| {
        for task in runner.app.hear_surface(vec![vec![0xb0, a, b]]) {
            runner.finish(task);
        }
    };
    press(&mut runner, 1, 127);
    assert_eq!(runner.app.project().tracks[1].volume, 1.25);
    let has_step = |runner: &Runner| {
        let project = runner.app.project();
        project.patterns[0].notes_of(project.channels[0].id).iter().any(|n| n.step_index() == 3)
    };
    let before = has_step(&runner);
    press(&mut runner, 20, 1);
    assert!(runner.app.project().channels[1].mute);
    assert_ne!(has_step(&runner), before);
    let in_song = runner.app.song_mode;
    press(&mut runner, 21, 1);
    assert_eq!(runner.app.track, runner.app.project().tracks[2].id);
    assert_eq!(runner.app.project().tracks[2].pan, -1.0);
    assert_ne!(runner.app.song_mode, in_song);
    assert_eq!(runner.app.surface.as_ref().unwrap().printed.borrow().trim(), runner.app.project().tracks[2].name);
    assert!(runner.errors().is_empty());
    press(&mut runner, 22, 1);
    assert!(runner.errors().iter().any(|e| e.contains("Mine was stopped")));
    press(&mut runner, 1, 0);
    assert_eq!(runner.app.project().tracks[1].volume, 1.25);
    runner.send(Message::Settings(SettingsAct::ControllerScript("Step grid".into())));
    assert_eq!(runner.app.surface.as_ref().unwrap().error, None);
    runner.send(Message::Settings(SettingsAct::ControllerScript(String::new())));
    assert!(runner.app.surface.is_none());
}

#[test]
fn plugins_have_presets_of_their_own_and_from_zestbay() {
    let mut runner = Runner::new("plugin-presets");
    let channel = runner.app.project().channels[0].id;
    let owner = zeststepper_engine::PluginOwner::Channel(channel);
    let plugin = |runner: &Runner| match &runner.app.project().channel(channel).unwrap().device {
        Device::Plugin(plugin) => plugin.clone(),
        other => panic!("{other:?}"),
    };
    let set = |runner: &mut Runner, value: f32| {
        let state = Some(format!("state {value}").into());
        runner.app.edit("Test", |p| {
            let new = zeststepper_model::PluginRef { format: "LV2".into(), uri: "urn:test/one".into(), name: "One".into(), ..Default::default() };
            p.channel_mut(channel).unwrap().device = Device::Plugin(zeststepper_model::PluginRef { params: vec![(4, value)], state, ..new });
        });
    };
    set(&mut runner, 0.25);
    runner.send(Message::Rename(Naming::Preset(owner)));
    runner.send(Message::Text("Soft".into()));
    runner.send(Message::Submit);
    assert_eq!(runner.app.own_presets(&runner.app.preset_kind(owner).unwrap()), ["Soft"]);
    set(&mut runner, 0.75);
    runner.send(Message::Preset(owner, PresetChoice::Own("Soft".into())));
    let chosen = plugin(&runner);
    assert_eq!((chosen.params.as_slice(), chosen.state.as_deref(), chosen.turn), ([(4, 0.25)].as_slice(), Some("state 0.25"), 1));
    runner.send(Message::Undo);
    assert_eq!((plugin(&runner).params[0].1, plugin(&runner).turn), (0.75, 0));

    let folder = runner.app.bay_files();
    std::fs::create_dir_all(&folder).unwrap();
    let store = serde_json::json!({ "plugins": { "urn:test/one": { "presets": { "Warm": { "params": [{ "port_index": 4, "value": 0.1 }] } } } } });
    std::fs::write(folder.join("presets.json"), store.to_string()).unwrap();
    assert_eq!(runner.app.bay_preset_names(owner), ["Warm"]);
    runner.send(Message::Preset(owner, PresetChoice::Bay("Warm".into())));
    assert_eq!((plugin(&runner).params, plugin(&runner).state), (vec![(4, 0.1)], None));
    runner.send(Message::RemovePreset(owner, "Soft".into()));
    assert!(runner.app.own_presets(&runner.app.preset_kind(owner).unwrap()).is_empty());
}

#[test]
fn a_project_offers_its_zestbay_session() {
    let mut run = Runner::new("session");
    let names = || vec!["Default".to_string(), "Studio".to_string()];
    run.app.sessions_known(Some("Default".into()), names());
    assert!(run.app.dialog.is_none());
    run.send(Message::BaySession(Some("Studio".into())));
    let file = run.folder.join("session.zeststep");
    run.send(Message::SaveTo(Some(file.clone())));
    run.send(Message::New);
    assert!(run.app.project().bay_session.is_none());
    run.send(Message::OpenPath(file.clone()));
    assert_eq!(run.app.project().bay_session.as_deref(), Some("Studio"));
    run.app.sessions_known(Some("Default".into()), names());
    assert!(matches!(&run.app.dialog, Some(zeststepper::dialogs::Dialog::BaySession(name)) if name == "Studio"));
    run.send(Message::SwitchBay("Studio".into()));
    assert!(run.app.dialog.is_none());
    run.app.sessions_known(Some("Default".into()), names());
    assert!(run.app.dialog.is_none(), "it is asked once");
    run.send(Message::OpenPath(file.clone()));
    run.app.sessions_known(Some("Studio".into()), names());
    assert!(run.app.dialog.is_none(), "the session is already open");
}
