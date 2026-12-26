use std::f32::consts::TAU;
use std::path::{Path, PathBuf};
use std::time::Duration;

use iced::{Size, Task};
use iced_test::Simulator;
use zestloops::app::{App, Options};
use zestloops::browser::Tab;
use zestloops::message::{BrowserAct, Dock, Message, SongAct};
use zestloops::pads::PadAct;
use zestloops::params;
use zestloops_model::file;
use zestloops_model::time::{TICKS_PER_QUARTER, TICKS_PER_STEP, Tick};
use zestloops_model::{ChannelId, ClipSource, Curve, Device, Note, ParamOwner, PatternId, Point, Project, SlotId, TrackId};

const BAR: Tick = TICKS_PER_QUARTER * 4;
const SIZE: Size = Size::new(1500.0, 920.0);
const CHORDS: [[u8; 4]; 4] = [[57, 60, 64, 67], [53, 57, 60, 64], [48, 55, 60, 64], [55, 59, 62, 69]];

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).expect("a folder for the pictures, or a project file to write"));
    if folder.extension().is_some_and(|e| e == file::EXTENSION) {
        return save(&folder);
    }
    std::fs::create_dir_all(&folder).unwrap();
    let mut app = App::boot(Options { silent: true, isolated: true, open: None }).0;
    let _ = app.update(Message::Resized(iced::window::Id::unique(), SIZE));
    let riser = folder.join("Riser.wav");
    write_riser(&riser);
    let song = Song::new(&riser);
    let task = app.replace_project(song.project.clone(), None, Default::default());
    run(&mut app, task);
    std::fs::remove_file(riser).unwrap();
    app.song.scale = 0.0119;
    app.song.lane_height = 40.0;

    let _ = app.update(Message::Browser(BrowserAct::Tab(Tab::Instruments)));
    show_pattern(&mut app, song.drums, song.kick);
    let _ = app.update(Message::Dock(Dock::Rack));
    shoot(&mut app, &folder, "song", 8.3, 400.0);

    show_pattern(&mut app, song.chords, song.keys);
    let _ = app.update(Message::Dock(Dock::Notes));
    app.dock_height = 560.0;
    app.show_notes();
    shoot(&mut app, &folder, "notes", 9.4, 560.0);

    let _ = app.update(Message::OpenChannel(song.pluck));
    show_pattern(&mut app, song.plucks, song.pluck);
    shoot(&mut app, &folder, "synth", 10.1, 440.0);

    show_pattern(&mut app, song.percussion, song.pads);
    let _ = app.update(Message::OpenChannel(song.pads));
    let _ = app.update(Message::Pads(PadAct::Press(56)));
    let _ = app.update(Message::Pads(PadAct::Release));
    shoot(&mut app, &folder, "pads", 10.6, 520.0);

    let _ = app.update(Message::Browser(BrowserAct::Tab(Tab::Effects)));
    show_pattern(&mut app, song.drums, song.kick);
    let _ = app.update(Message::Track(song.drum_bus));
    let _ = app.update(Message::Dock(Dock::Mixer));
    shoot(&mut app, &folder, "mixer", 11.5, 420.0);

    let _ = app.update(Message::OpenSlot(song.equaliser));
    shoot(&mut app, &folder, "equaliser", 11.9, 430.0);

    let _ = app.update(Message::Track(app.project().master().id));
    let _ = app.update(Message::Dock(Dock::Analysis));
    shoot(&mut app, &folder, "analysis", 18.6, 480.0);
}

fn save(path: &Path) {
    assert!(!path.exists(), "{} exists already", path.display());
    let riser = std::env::temp_dir().join(format!("zestloops-demo-{}", std::process::id())).join("Riser.wav");
    let folder = riser.parent().unwrap();
    std::fs::create_dir_all(folder).unwrap();
    write_riser(&riser);
    let mut project = Song::new(&riser).project;
    let sound = std::fs::read(&riser).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
    project.samples.iter_mut().for_each(|s| s.path = "Riser.wav".into());
    file::save(&project, path, |_| Some(sound.clone())).unwrap();
}

fn show_pattern(app: &mut App, pattern: PatternId, channel: ChannelId) {
    let _ = app.update(Message::Pattern(pattern));
    let _ = app.update(Message::Channel(channel));
}

fn play(app: &mut App, bar: f64) {
    if app.is_playing() {
        let _ = app.update(Message::Play);
        tick(app, 5);
    }
    let _ = app.update(Message::SongMode(true));
    let from = (bar - 1.0) * BAR as f64;
    let _ = app.update(Message::Song(SongAct::Seek(from - BAR as f64)));
    let _ = app.update(Message::Play);
    while app.tick() < from {
        tick(app, 1);
    }
}

fn tick(app: &mut App, times: usize) {
    for _ in 0..times {
        std::thread::sleep(Duration::from_millis(16));
        let _ = app.update(Message::Tick);
    }
}

fn shoot(app: &mut App, folder: &Path, name: &str, bar: f64, height: f32) {
    app.dock_height = height;
    play(app, bar);
    app.toasts.clear();
    app.info.connected = true;
    app.song.from = 0.0;
    let mut ui = Simulator::with_size(iced::Settings::default(), app.size, app.view());
    let picture = ui.snapshot(&zestloops::theme::iced_theme()).unwrap();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        if entry.file_name().to_string_lossy().starts_with(&format!("{name}-")) {
            std::fs::remove_file(entry.path()).unwrap();
        }
    }
    assert!(picture.matches_image(folder.join(name)).unwrap());
}

fn run(app: &mut App, task: Task<Message>) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let Some(mut stream) = iced_runtime::task::into_stream(task) else { return };
    while let Some(action) = runtime.block_on(futures::StreamExt::next(&mut stream)) {
        if let iced_runtime::Action::Output(message) = action {
            let _ = app.update(message);
        }
    }
}

fn write_riser(path: &Path) {
    let count = 176_400;
    let mut noise = 1_u32;
    let mut held = 0.0;
    let wave: Vec<f32> = (0..count).map(|i| {
        let along = i as f32 / count as f32;
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let white = noise as f32 / u32::MAX as f32 * 2.0 - 1.0;
        held += (white - held) * (0.02 + along * 0.6);
        let tone = (TAU * (110.0 + 660.0 * along * along) * i as f32 / 44_100.0).sin();
        let beat = 0.65 + 0.35 * (TAU * along * (4.0 + 28.0 * along)).cos();
        (held * 0.8 + tone * 0.2) * along.powf(1.6) * beat
    }).collect();
    zestloops_audio::wav::write_all(path, &wave, &wave, 44_100, zestloops_audio::wav::Depth::Sixteen).unwrap();
}

struct Song {
    project: Project,
    drums: PatternId,
    chords: PatternId,
    plucks: PatternId,
    percussion: PatternId,
    kick: ChannelId,
    keys: ChannelId,
    pluck: ChannelId,
    pads: ChannelId,
    drum_bus: TrackId,
    equaliser: SlotId,
}

fn device(kind: &str, preset: &str) -> Device {
    let mut device = Device::built_in(kind);
    let found = zestloops_dsp::presets(kind).iter().find(|p| p.name == preset).unwrap_or_else(|| panic!("{kind}: {preset}"));
    if let Device::BuiltIn { params, .. } = &mut device {
        params.extend(found.values.iter().map(|(id, value)| (id.to_string(), *value)));
    }
    device
}

fn hits(steps: &[(usize, f32)]) -> Vec<Note> {
    steps.iter().map(|(step, velocity)| Note { velocity: *velocity, ..Note::step(*step) }).collect()
}

impl Song {
    fn new(riser: &Path) -> Self {
        let mut p = Project::empty();
        p.name = "Demo".into();
        p.bpm = 122.0;
        p.swing = 0.12;
        let mut channel = |name: &str, kind: &str, preset: &str, volume: f32, pan: f32| {
            let sound = match name {
                "Bass" => adjusted(device(kind, preset), &[("volume", -3.0), ("cutoff", 650.0)]),
                "Pad" => adjusted(device(kind, preset), &[("volume", -5.0)]),
                _ => device(kind, preset),
            };
            let id = p.add_channel(name, sound);
            let track = p.add_track(name);
            let channel = p.channel_mut(id).unwrap();
            (channel.track, channel.volume, channel.pan) = (track, volume, pan);
            (id, track)
        };
        let (kick, kick_track) = channel("Kick", "drum", "Hard kick", 0.72, 0.0);
        let (snare, snare_track) = channel("Snare", "drum", "Snare", 0.78, 0.0);
        let (clap, clap_track) = channel("Clap", "drum", "Clap", 0.95, 0.1);
        let (hat, hat_track) = channel("Closed hat", "drum", "Closed hat", 0.78, -0.2);
        let (open, open_track) = channel("Open hat", "drum", "Open hat", 0.78, 0.25);
        let (bass, bass_track) = channel("Bass", "synth", "Round bass", 0.9, 0.0);
        let (keys, keys_track) = channel("Keys", "fm", "Electric piano", 0.78, -0.1);
        let (pad, pad_track) = channel("Pad", "wavetable", "Moving pad", 0.78, 0.0);
        let (pluck, pluck_track) = channel("Pluck", "synth", "Pluck", 0.9, 0.2);
        let pads = p.add_channel("Percussion", Device::Patch(zestloops::patches::kit()));
        let pads_track = p.add_track("Percussion");
        (p.channel_mut(pads).unwrap().track, p.channel_mut(pads).unwrap().volume) = (pads_track, 0.7);
        let drum_bus = p.add_track("Drums");
        let rise = p.add_track("Riser");
        let space = p.add_track("Reverb");
        let echo = p.add_track("Echo");
        let master = p.master().id;
        for track in [kick_track, snare_track, clap_track, hat_track, open_track, pads_track] {
            p.set_send(track, master, None);
            p.set_send(track, drum_bus, Some(1.0));
        }
        for (track, to, level) in [(snare_track, space, 0.5), (keys_track, space, 0.6), (pad_track, space, 0.7), (pluck_track, space, 0.5), (pluck_track, echo, 0.8), (keys_track, echo, 0.4), (rise, space, 0.6)] {
            p.set_send(track, to, Some(level));
        }
        let levels = [(kick_track, 0.9), (snare_track, 0.95), (clap_track, 0.95), (hat_track, 0.84), (open_track, 0.72), (bass_track, 0.92), (keys_track, 0.74), (pad_track, 0.85), (pluck_track, 0.85), (pads_track, 0.6), (rise, 0.7), (drum_bus, 0.94), (space, 0.85), (echo, 0.8)];
        for (track, volume) in levels {
            p.track_mut(track).unwrap().volume = volume;
        }
        for (track, pan) in [(hat_track, -0.25), (open_track, 0.3), (keys_track, -0.15), (pluck_track, 0.25)] {
            p.track_mut(track).unwrap().pan = pan;
        }
        let equaliser = p.add_effect(drum_bus, adjusted(Device::built_in("eq"), &[("low_gain", 2.0), ("mid_a_gain", -4.0), ("mid_b_gain", 2.5), ("high_gain", 3.5)])).unwrap();
        p.add_effect(drum_bus, device("compressor", "Glue"));
        p.add_effect(drum_bus, device("distortion", "Warm"));
        p.add_effect(kick_track, device("eq", "Kick"));
        let ducked = p.add_effect(bass_track, adjusted(device("compressor", "Pump from a key"), &[("threshold", -22.0), ("ratio", 4.0), ("release", 130.0)])).unwrap();
        p.set_sidechain(ducked, Some(kick_track));
        p.add_effect(keys_track, device("chorus", "Wide"));
        p.add_effect(pad_track, device("eq", "Clear the lows"));
        p.add_effect(pad_track, device("flanger", "Slow sweep"));
        p.add_effect(space, device("reverb", "Hall"));
        p.add_effect(echo, device("delay", "Ping-pong"));
        p.add_effect(master, device("multiband", "Glue"));
        p.add_effect(master, Device::built_in("limiter"));

        let drums = p.patterns[0].id;
        let pattern = |p: &mut Project, name: &str, steps: usize| {
            let id = p.add_pattern();
            p.pattern_mut(id).unwrap().name = name.into();
            p.set_steps(id, steps);
            id
        };
        p.pattern_mut(drums).unwrap().name = "Drums".into();
        let fill = pattern(&mut p, "Fill", 16);
        let bass_line = pattern(&mut p, "Bass line", 64);
        let chords = pattern(&mut p, "Chords", 64);
        let held_chords = pattern(&mut p, "Pads", 64);
        let plucks = pattern(&mut p, "Plucks", 64);
        let percussion = pattern(&mut p, "Percussion", 32);
        let hats: Vec<_> = (0..16).map(|i| (i, [0.85, 0.45, 0.65, 0.4][i % 4])).filter(|(i, _)| *i != 14).collect();
        p.set_notes(drums, kick, hits(&[(0, 0.95), (4, 0.9), (8, 0.95), (11, 0.55), (12, 0.9)]));
        p.set_notes(drums, snare, hits(&[(4, 0.85), (12, 0.9), (15, 0.35)]));
        p.set_notes(drums, clap, hits(&[(4, 0.7), (12, 0.75)]));
        p.set_notes(drums, hat, hits(&hats));
        p.set_notes(drums, open, hits(&[(2, 0.6), (6, 0.7), (10, 0.6), (14, 0.8)]));
        p.set_notes(fill, kick, hits(&[(0, 0.95), (3, 0.7), (6, 0.8), (10, 0.8)]));
        p.set_notes(fill, snare, hits(&[(4, 0.85), (8, 0.5), (10, 0.6), (12, 0.7), (13, 0.75), (14, 0.85), (15, 0.95)]));
        p.set_notes(fill, hat, hits(&[(0, 0.8), (2, 0.6), (4, 0.8), (6, 0.6)]));

        let struck = [(3, 37, 0.7), (6, 56, 0.6), (9, 37, 0.6), (11, 56, 0.75), (14, 47, 0.7), (19, 37, 0.7), (22, 56, 0.6), (25, 37, 0.6), (27, 56, 0.75), (28, 50, 0.8), (29, 47, 0.75), (30, 45, 0.8), (31, 45, 0.7)];
        p.set_notes(percussion, pads, struck.map(|(step, key, velocity)| Note { key, velocity, ..Note::step(step) }).into());

        let roots = [33_u8, 29, 36, 31];
        let mut low = Vec::new();
        let mut keyed = Vec::new();
        let mut held = Vec::new();
        let mut high = Vec::new();
        for (bar, (root, chord)) in roots.iter().zip(CHORDS).enumerate() {
            let at = bar as Tick * BAR;
            for (step, length, up, velocity) in [(0, 3, 0, 0.9), (3, 2, 0, 0.7), (6, 2, 12, 0.75), (8, 3, 0, 0.85), (11, 2, 7, 0.7), (14, 2, 12, 0.65)] {
                low.push(Note { velocity, ..Note::new(at + step * TICKS_PER_STEP, length * TICKS_PER_STEP - 30, root + up) });
            }
            for (step, length, velocity) in [(0, 5, 0.8), (6, 3, 0.6), (10, 5, 0.7)] {
                keyed.extend(chord.iter().enumerate().map(|(i, key)| Note { velocity: velocity - i as f32 * 0.05, ..Note::new(at + step * TICKS_PER_STEP, length * TICKS_PER_STEP - 40, *key) }));
            }
            held.extend([chord[0] - 12, chord[1], chord[2], chord[3]].map(|key| Note { velocity: 0.6, ..Note::new(at, BAR - 60, key) }));
            for step in 0..16_u32 {
                let order = [0, 2, 1, 3, 2, 3, 1, 2];
                if step % 8 != 5 {
                    let key = chord[order[step as usize % 8]] + 12 + if step >= 8 && step % 4 == 3 { 12 } else { 0 };
                    high.push(Note { velocity: 0.5 + 0.3 * ((step % 4 == 0) as u8 as f32), ..Note::new(at + step * TICKS_PER_STEP, TICKS_PER_STEP - 20, key) });
                }
            }
        }
        p.set_notes(bass_line, bass, low);
        p.set_notes(chords, keys, keyed);
        p.set_notes(held_chords, pad, held);
        p.set_notes(plucks, pluck, high);

        let names = ["Drums", "Percussion", "Bass", "Keys", "Pad", "Pluck", "Riser", "Pluck cutoff", "Pad volume"];
        let lanes: Vec<_> = p.lanes.iter().map(|l| l.id).collect();
        p.lanes.iter_mut().zip(names).for_each(|(lane, name)| lane.name = name.into());
        for bar in (4..12).chain(16..24) {
            let which = if matches!(bar, 11 | 23) { fill } else { drums };
            p.add_clip(lanes[0], bar * BAR, BAR, ClipSource::Pattern(which));
        }
        for bar in [8, 10, 16, 18, 20, 22] {
            p.add_clip(lanes[1], bar * BAR, 2 * BAR, ClipSource::Pattern(percussion));
        }
        for (lane, pattern, bars) in [(2, bass_line, &[4_u32, 8, 16, 20][..]), (3, chords, &[0, 4, 8, 16, 20]), (4, held_chords, &[0, 8, 12, 16, 20]), (5, plucks, &[8, 12, 16, 20])] {
            for bar in bars {
                p.add_clip(lanes[lane], bar * BAR, 4 * BAR, ClipSource::Pattern(pattern));
            }
        }
        let sample = p.add_sample(riser.to_path_buf());
        for bar in [2, 14] {
            p.add_clip(lanes[6], bar * BAR, 2 * BAR, ClipSource::audio(sample, rise));
        }
        let cutoff = params::target(ParamOwner::Channel(pluck), "cutoff");
        let sweep = [(0, 500.0, 0.4), (4 * BAR, 6000.0, -0.3), (6 * BAR, 700.0, 0.5), (8 * BAR, 9000.0, 0.0), (12 * BAR, 1500.0, 0.0), (15 * BAR, 12000.0, 0.0), (16 * BAR, 500.0, 0.0)];
        let volume = params::track(pad_track, "volume");
        let swell = [(0, 0.5, 0.3), (4 * BAR, 1.0, 0.0), (7 * BAR, 0.6, 0.3), (8 * BAR, 0.9, 0.0), (12 * BAR, 0.7, 0.0), (15 * BAR, 1.1, 0.0), (16 * BAR, 0.4, 0.0)];
        for (lane, name, target, points) in [(7, "Pluck cutoff", cutoff, sweep), (8, "Pad volume", volume, swell)] {
            let id = p.add_automation(name, target, 0.5, 16 * BAR);
            p.automation_mut(id).unwrap().points = points.map(|(tick, value, bend)| Point { tick, value, curve: Curve::Bend(bend) }).into();
            p.add_clip(lanes[lane], 8 * BAR, 16 * BAR, ClipSource::Automation(id));
        }
        for (bar, name) in [(0, "Intro"), (4, "Verse"), (8, "Chorus"), (12, "Break"), (16, "Chorus")] {
            p.add_marker(bar * BAR);
            p.markers.iter_mut().find(|m| m.tick == bar * BAR).unwrap().name = name.into();
        }
        Self { project: p, drums, chords, plucks, percussion, kick, keys, pluck, pads, drum_bus, equaliser }
    }
}

fn adjusted(mut device: Device, values: &[(&str, f32)]) -> Device {
    if let Device::BuiltIn { kind, params, .. } = &mut device {
        for (id, value) in values {
            assert!(zestloops_dsp::device(kind).unwrap().param(id).is_some(), "{kind}: {id}");
            params.insert(id.to_string(), *value);
        }
    }
    device
}
