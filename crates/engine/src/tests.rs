use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use zeststepper_dsp::Sample;
use zeststepper_model::patch::{PATCH_IN, PATCH_OUT, Patch};
use zeststepper_model::{
    Arp, ChannelId, ClipSource, Device, Echo, Meter, MeterChange, Note, NoteValue, Order, ParamOwner, ParamTarget, Project, Sound,
    Source, TICKS_PER_STEP, TrackId, Wave, Zone,
};

use crate::bank::SampleBank;
use crate::controller::Controller;
use crate::engine::{Engine, Message, MidiIn, Start};
use crate::graph::ParamRef;
use crate::render::{Settings, render};
use crate::score::PlayMode;

const RATE: f32 = 48_000.0;
const STEP: usize = 6000;

struct Counting;

thread_local! {
    static WATCHED: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

fn count() {
    let _ = WATCHED.try_with(|w| {
        if w.get() {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
        }
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        count();
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

struct Bench {
    project: Project,
    samples: SampleBank,
}

struct Running {
    controller: Controller,
    engine: Engine,
}

impl Bench {
    fn new() -> Self {
        Self { project: Project::empty(), samples: SampleBank::new() }
    }

    fn sample(&mut self, name: &str, data: Vec<f32>) -> zeststepper_model::SampleId {
        let id = self.project.add_sample(name.into());
        self.samples.insert(id, Arc::new(Sample::mono(data, RATE)));
        id
    }

    fn click(&mut self, name: &str) -> ChannelId {
        let mut data = vec![0.0; 64];
        data[0] = 1.0;
        let sample = self.sample(name, data);
        let id = self.project.add_channel(name, Device::sampler(sample));
        self.project.channel_mut(id).unwrap().volume = 1.0;
        id
    }

    fn steps(&mut self, channel: ChannelId, steps: &[usize]) {
        let pattern = self.project.patterns[0].id;
        for step in steps {
            self.project.toggle_step(pattern, channel, *step, true);
        }
        for note in &mut Arc::make_mut(&mut self.project.patterns[0]).notes.get_mut(&channel).unwrap().iter_mut() {
            note.velocity = 1.0;
        }
    }

    fn pattern(&self) -> PlayMode {
        PlayMode::Pattern(self.project.patterns[0].id)
    }

    fn start(&self, mode: PlayMode) -> Running {
        let (mut controller, engine) = Controller::new(RATE, None, Arc::new(|| {}), false);
        controller.sync(&Arc::new(self.project.clone()), mode, &self.samples);
        controller.send(Message::Play(Start::Now));
        Running { controller, engine }
    }

    fn render(&self, mode: PlayMode) -> Vec<f32> {
        let mut out = Vec::new();
        let settings = Settings { rate: RATE, mode, start: 0.0, longest_tail: 2.0, stems: vec![] };
        render(&Arc::new(self.project.clone()), &self.samples, &settings, None, &mut |_| true, &mut |o| {
            out.extend_from_slice(o.left);
            Ok(())
        })
        .unwrap();
        out
    }
}

impl Running {
    fn run(&mut self, frames: usize, size: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
        for (l, r) in left.chunks_mut(size).zip(right.chunks_mut(size)) {
            self.engine.process(l, r, &[]);
        }
        (left, right)
    }
}

fn hits(data: &[f32]) -> Vec<usize> {
    data.iter().enumerate().filter(|(_, x)| x.abs() > 0.5).map(|(i, _)| i).collect()
}

fn peak(data: &[f32]) -> f32 {
    data.iter().fold(0.0, |a, x| a.max(x.abs()))
}

#[test]
fn steps_land_on_their_sample_whatever_the_buffer_size() {
    let mut bench = Bench::new();
    let click = bench.click("click");
    bench.steps(click, &[0, 3, 4, 15]);
    let expected: Vec<usize> =
        (0..3).flat_map(|bar| [0, 3, 4, 15].map(|s| (bar * 16 + s) * STEP)).collect();
    for size in [64, 256, 441, 1024, 4096] {
        let (left, right) = bench.start(bench.pattern()).run(16 * 3 * STEP, size);
        assert_eq!(hits(&left), expected, "buffers of {size}");
        assert_eq!(left, right);
    }
}

#[test]
fn a_loop_keeps_time_at_an_uneven_tempo() {
    let mut bench = Bench::new();
    let click = bench.click("click");
    bench.steps(click, &[0]);
    bench.project.bpm = 137.31;
    let bar = 4.0 * 60.0 / 137.31 * RATE as f64;
    let (left, _) = bench.start(bench.pattern()).run((bar * 40.0) as usize, 512);
    let hits = hits(&left);
    assert_eq!(hits.len(), 40);
    for (i, hit) in hits.iter().enumerate() {
        assert!((*hit as f64 - i as f64 * bar).abs() <= 1.5, "bar {i} at {hit}");
    }
}

#[test]
fn recording_can_play_on_past_the_loop() {
    let mut bench = Bench::new();
    let click = bench.click("click");
    bench.steps(click, &[0]);
    let run = |plays_on: bool, bench: &Bench| {
        let mut player = bench.start(bench.pattern());
        player.controller.send(Message::PlayOn(plays_on));
        hits(&player.run(40 * STEP, 512).0).len()
    };
    assert_eq!((run(false, &bench), run(true, &bench)), (3, 1));
}

#[test]
fn swing_moves_every_second_step() {
    let mut bench = Bench::new();
    let click = bench.click("click");
    bench.steps(click, &[0, 1, 2]);
    bench.project.swing = 0.5;
    let (left, _) = bench.start(bench.pattern()).run(4 * STEP, 256);
    assert_eq!(hits(&left), [0, STEP + STEP / 4, 2 * STEP]);
}

#[test]
fn delayed_tracks_stay_in_line_with_the_rest() {
    let mut bench = Bench::new();
    let (a, b) = (bench.click("a"), bench.click("b"));
    bench.steps(a, &[2]);
    bench.steps(b, &[2]);
    let (left, right) = (bench.project.add_track("A"), bench.project.add_track("B"));
    bench.project.channel_mut(a).unwrap().track = left;
    bench.project.channel_mut(b).unwrap().track = right;
    bench.project.track_mut(left).unwrap().pan = -1.0;
    bench.project.track_mut(right).unwrap().pan = 1.0;
    bench.project.add_effect(left, Device::built_in("limiter")).unwrap();
    let mut running = bench.start(bench.pattern());
    let (l, r) = running.run(4 * STEP, 256);
    let delay = running.engine.latency();
    assert!(delay > 0);
    assert_eq!((hits(&l), hits(&r)), (vec![2 * STEP + delay], vec![2 * STEP + delay]));
    let exported = bench.render(bench.pattern());
    assert_eq!(hits(&exported), [2 * STEP]);
}

#[test]
fn sends_and_sidechains_reach_the_right_track() {
    let mut bench = Bench::new();
    let tone = bench.sample("tone", vec![0.5; 96_000]);
    let kick = bench.sample("kick", vec![1.0; 4800]);
    let pad = bench.project.add_channel("Pad", Device::sampler(tone));
    let kick = bench.project.add_channel("Kick", Device::sampler(kick));
    bench.steps(pad, &[0]);
    bench.steps(kick, &[4]);
    let (pads, kicks) = (bench.project.add_track("Pads"), bench.project.add_track("Kicks"));
    bench.project.channel_mut(pad).unwrap().track = pads;
    bench.project.channel_mut(kick).unwrap().track = kicks;
    let master = bench.project.master().id;
    assert!(bench.project.set_send(kicks, master, None));
    let slot = bench.project.add_effect(pads, Device::built_in("compressor")).unwrap();
    assert!(bench.project.set_sidechain(slot, Some(kicks)));
    let (left, _) = bench.start(bench.pattern()).run(8 * STEP, 256);
    let (before, during) = (peak(&left[3 * STEP..4 * STEP - 10]), left[4 * STEP + 4000].abs());
    assert!(during < before * 0.5, "{before} {during}");
}

#[test]
fn mute_solo_and_level_changes_are_heard() {
    let mut bench = Bench::new();
    let tone = bench.sample("tone", vec![0.5; 480_000]);
    let a = bench.project.add_channel("A", Device::sampler(tone));
    let b = bench.project.add_channel("B", Device::sampler(tone));
    bench.steps(a, &[0]);
    bench.steps(b, &[0]);
    for (id, pan) in [(a, -1.0), (b, 1.0)] {
        let channel = bench.project.channel_mut(id).unwrap();
        (channel.pan, channel.volume) = (pan, 1.0);
    }
    let mut running = bench.start(bench.pattern());
    let mode = bench.pattern();
    let mut change = |running: &mut Running, edit: &dyn Fn(&mut Project)| {
        edit(&mut bench.project);
        running.controller.sync(&Arc::new(bench.project.clone()), mode, &bench.samples);
        let (left, right) = running.run(4800, 256);
        (left[4799], right[4799])
    };
    let near = |got: (f32, f32), want: (f32, f32)| {
        assert!((got.0 - want.0).abs() < 0.01 && (got.1 - want.1).abs() < 0.01, "{got:?} {want:?}");
    };
    near(change(&mut running, &|_| ()), (0.5, 0.5));
    near(change(&mut running, &|p| p.channel_mut(a).unwrap().mute = true), (0.0, 0.5));
    near(change(&mut running, &|p| p.channel_mut(a).unwrap().solo = true), (0.5, 0.0));
    near(change(&mut running, &|p| p.channel_mut(a).unwrap().volume = 0.5), (0.125, 0.0));
    let added = change(&mut running, &|p| {
        let master = p.master().id;
        p.add_effect(master, Device::built_in("gain")).unwrap();
    });
    near(added, (0.125, 0.0));
}

#[test]
fn automation_moves_a_fader_and_lets_go_when_stopped() {
    let mut bench = Bench::new();
    let tone = bench.sample("tone", vec![0.5; 480_000]);
    let lane = bench.project.lanes[0].id;
    let master = bench.project.master().id;
    let bar = bench.project.meter.ticks_per_bar();
    bench.project.add_clip(lane, 0, bar * 2, ClipSource::audio(tone, master));
    let target = ParamTarget { owner: ParamOwner::Track(master), param: "volume".into() };
    let fade = bench.project.add_automation("Volume", target, 0.0, bar);
    bench.project.automation_mut(fade).unwrap().points[1].value = 1.0;
    let lane = bench.project.lanes[1].id;
    bench.project.add_clip(lane, 0, bar, ClipSource::Automation(fade));
    let mut running = bench.start(PlayMode::Song);
    let (left, _) = running.run(120_000, 256);
    assert!(left[2000].abs() < 0.01);
    assert!((left[48_000] - 0.125).abs() < 0.01, "{}", left[48_000]);
    assert!((left[110_000] - 0.5).abs() < 0.01, "{}", left[110_000]);
    running.controller.send(Message::Seek(bar as f64 / 2.0));
    let (left, _) = running.run(2048, 256);
    assert!((left[2047] - 0.125).abs() < 0.02, "{}", left[2047]);
    running.controller.send(Message::Stop);
    let (left, _) = running.run(4800, 256);
    assert_eq!(left[4799], 0.0);
}

#[test]
fn audio_clips_follow_offsets_and_tempo_changes() {
    let mut bench = Bench::new();
    let ramp = bench.sample("ramp", (0..96_000).map(|i| i as f32 / 96_000.0).collect());
    let (lane, other) = (bench.project.lanes[0].id, bench.project.lanes[1].id);
    let master = bench.project.master().id;
    let source = ClipSource::audio(ramp, master);
    let clip = bench.project.add_clip(lane, 960, 1920, source);
    bench.project.split_clip(clip, 1920).unwrap();
    let out = bench.render(PlayMode::Song);
    assert_eq!(out[23_000], 0.0);
    assert!((out[24_000 + 12_000] - 0.125).abs() < 1e-3);
    assert!((out[48_000 + 12_000] - 0.375).abs() < 1e-3, "{}", out[60_000]);
    let target = ParamTarget { owner: ParamOwner::Project, param: "tempo".into() };
    let tempo = bench.project.add_automation("Tempo", target, 60.0, 3840);
    bench.project.add_clip(other, 0, 3840, ClipSource::Automation(tempo));
    let slow = bench.render(PlayMode::Song);
    assert_eq!(slow[47_000], 0.0);
    assert!((slow[48_000 + 24_000] - 0.25).abs() < 1e-3, "{}", slow[72_000]);
}

#[test]
fn audio_clips_are_stretched_reversed_and_faded() {
    let mut bench = Bench::new();
    let ramp = bench.sample("ramp", (0..48_000).map(|i| i as f32 / 48_000.0).collect());
    let (lane, master) = (bench.project.lanes[0].id, bench.project.master().id);
    let clip = bench.project.add_clip(lane, 0, 1920, ClipSource::audio(ramp, master));
    let set = |bench: &mut Bench, sound: Sound| {
        if let ClipSource::Audio { sound: old, .. } = &mut bench.project.clip_mut(clip).unwrap().source {
            *old = sound;
        }
        bench.render(PlayMode::Song)
    };
    let tape = set(&mut bench, Sound { speed: 2.0, keep_pitch: false, ..Sound::default() });
    assert!((tape[12_000] - 0.5).abs() < 1e-3 && peak(&tape[24_100..]) == 0.0, "{}", tape[12_000]);
    let back = set(&mut bench, Sound { reverse: true, ..Sound::default() });
    assert!((back[12_000] - 0.75).abs() < 1e-3, "{}", back[12_000]);
    let fade = set(&mut bench, Sound { fade_in: 960, fade_out: 960, ..Sound::default() });
    assert!((fade[12_000] - 0.125).abs() < 1e-3 && (fade[36_000] - 0.375).abs() < 1e-3);
    let other = bench.project.add_track("Other");
    let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * std::f32::consts::TAU * 200.0 / RATE).sin()).collect();
    let tone = bench.sample("tone", tone);
    bench.project.clips.clear();
    let sound = Sound { beats: 4, pitch: 12.0, ..Sound::default() };
    bench.project.add_clip(lane, 0, 3840, ClipSource::Audio { sample: tone, track: other, gain: 1.0, sound });
    assert_eq!(bench.samples.missing(&bench.project), [(tone, 40_000)]);
    let out = bench.render(PlayMode::Song);
    let middle = &out[24_000..72_000];
    let turns = middle.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    assert!(turns.abs_diff(400) < 8 && peak(&out[80_000..90_000]) > 0.8, "{turns}");
}

#[test]
fn samples_that_load_late_are_heard() {
    let mut bench = Bench::new();
    let id = bench.project.add_sample("late".into());
    let (lane, master) = (bench.project.lanes[0].id, bench.project.master().id);
    bench.project.add_clip(lane, 0, 3840, ClipSource::audio(id, master));
    let project = Arc::new(bench.project.clone());
    let mut running = bench.start(PlayMode::Song);
    running.controller.sync(&project, PlayMode::Song, &bench.samples);
    bench.samples.insert(id, Arc::new(Sample::mono(vec![0.5; 96_000], RATE)));
    running.controller.sync(&project, PlayMode::Song, &bench.samples);
    assert!((peak(&running.run(4800, 256).0) - 0.5).abs() < 0.01);
}

#[test]
fn a_touched_control_is_not_moved_by_its_automation() {
    let mut bench = Bench::new();
    let tone = bench.sample("tone", vec![0.5; 480_000]);
    let (lane, other) = (bench.project.lanes[0].id, bench.project.lanes[1].id);
    let master = bench.project.master().id;
    bench.project.add_clip(lane, 0, 7680, ClipSource::audio(tone, master));
    let target = ParamTarget { owner: ParamOwner::Track(master), param: "volume".into() };
    let quiet = bench.project.add_automation("Volume", target.clone(), 0.0, 3840);
    bench.project.add_clip(other, 0, 7680, ClipSource::Automation(quiet));
    let mut running = bench.start(PlayMode::Song);
    running.controller.touch(&target, true);
    assert!((running.run(9600, 256).0[9599] - 0.5).abs() < 0.01);
    running.controller.touch(&target, false);
    assert!(running.run(9600, 256).0[9599].abs() < 0.01);
}

#[test]
fn controls_are_reported_and_linked_ones_stay_out_of_the_instrument() {
    let mut bench = Bench::new();
    let target = ParamTarget { owner: ParamOwner::Project, param: "tempo".into() };
    bench.project.link_control(2, 74, target);
    let mut running = bench.start(bench.pattern());
    let (mut left, mut right) = (vec![0.0; 256], vec![0.0; 256]);
    running.engine.process(&mut left, &mut right, &[MidiIn { offset: 3, data: [0xb2, 74, 100] }]);
    assert_eq!(running.engine.link_count(), 1);
    assert_eq!(running.controller.poll().controls, [[0xb2, 74, 100]]);
    bench.project.controls.clear();
    let mode = bench.pattern();
    running.controller.sync(&Arc::new(bench.project.clone()), mode, &bench.samples);
    running.engine.process(&mut left, &mut right, &[]);
    assert_eq!(running.engine.link_count(), 0);
}

#[test]
fn a_song_places_trims_and_repeats_patterns() {
    let mut bench = Bench::new();
    let click = bench.click("click");
    bench.steps(click, &[0, 8]);
    let source = ClipSource::Pattern(bench.project.patterns[0].id);
    let lane = bench.project.lanes[0].id;
    bench.project.add_clip(lane, 0, TICKS_PER_STEP * 24, source);
    let trimmed = bench.project.add_clip(lane, TICKS_PER_STEP * 32, TICKS_PER_STEP * 16, source);
    bench.project.clip_mut(trimmed).unwrap().offset = TICKS_PER_STEP * 4;
    let muted = bench.project.add_clip(lane, TICKS_PER_STEP * 48, TICKS_PER_STEP * 16, source);
    bench.project.clip_mut(muted).unwrap().mute = true;
    let out = bench.render(PlayMode::Song);
    assert_eq!(hits(&out), [0, 8, 16, 36, 44].map(|s| s * STEP));
}

#[test]
fn notes_end_when_they_should_and_never_hang() {
    let mut bench = Bench::new();
    let synth = bench.project.add_channel("Synth", Device::built_in("synth"));
    let pattern = bench.project.patterns[0].id;
    let mut chord: Vec<Note> = [60, 64, 67].map(|key| Note::new(0, TICKS_PER_STEP * 4, key)).to_vec();
    chord.push(Note::new(TICKS_PER_STEP * 14, TICKS_PER_STEP * 40, 72));
    bench.project.set_notes(pattern, synth, chord);
    bench.project.set_steps(pattern, 16);
    let mut running = bench.start(bench.pattern());
    let (left, _) = running.run(16 * STEP, 512);
    assert!(peak(&left[..4 * STEP]) > 0.05);
    assert!(peak(&left[9 * STEP..14 * STEP]) < 1e-3);
    running.run(16 * STEP + 100, 512);
    let voices = |running: &Running| running.controller.shared.voices.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(voices(&running), 3);
    running.controller.send(Message::Stop);
    running.run(512, 512);
    assert_eq!(voices(&running), 0);
    running.controller.note_on(synth, 60, 0.8);
    running.run(512, 512);
    assert_eq!(voices(&running), 1);
    running.controller.note_off(synth, 60);
    running.run(96_000, 512);
    assert_eq!(voices(&running), 0);
    assert_eq!(peak(&running.run(4800, 512).0), 0.0);
}

#[test]
fn an_edit_while_playing_does_not_cut_a_held_note() {
    let mut bench = Bench::new();
    let tone = bench.sample("tone", vec![0.5; 480_000]);
    let held = bench.project.add_channel("Held", Device::sampler(tone));
    bench.project.channel_mut(held).unwrap().volume = 1.0;
    bench.steps(held, &[0]);
    let mode = bench.pattern();
    let mut running = bench.start(mode);
    running.run(STEP, 256);
    bench.project.add_track("New");
    let first = bench.project.add_channel("First", Device::built_in("drum"));
    bench.project.move_channel(first, 0);
    let pattern = bench.project.patterns[0].id;
    bench.project.toggle_step(pattern, first, 15, true);
    running.controller.sync(&Arc::new(bench.project.clone()), mode, &bench.samples);
    let (left, _) = running.run(STEP, 256);
    assert!(left.iter().all(|x| (x - 0.4).abs() < 0.11), "{:?}", left.iter().copied().reduce(f32::min));
}

#[test]
fn midi_is_played_and_reported_with_its_place_in_the_song() {
    let mut bench = Bench::new();
    let click = bench.click("click");
    let mut running = bench.start(bench.pattern());
    running.controller.set_live_channel(Some(click));
    running.controller.send(Message::Record(true));
    let (mut left, mut right) = (vec![0.0; 1024], vec![0.0; 1024]);
    let on = MidiIn { offset: 500, data: [0x90, 60, 127] };
    running.engine.process(&mut left, &mut right, &[on]);
    assert_eq!(hits(&left), [500]);
    let off = MidiIn { offset: 0, data: [0x90, 60, 0] };
    running.engine.process(&mut left, &mut right, &[off]);
    let live = running.controller.poll().notes;
    assert_eq!(live.len(), 2);
    assert!(live[0].1.on && live[0].1.recording && !live[1].1.on);
    assert!((live[0].1.tick - 500.0 / 25.0).abs() < 1e-6, "{}", live[0].1.tick);
}

#[test]
fn the_pedal_holds_notes_until_it_is_lifted() {
    let mut bench = Bench::new();
    let click = bench.click("click");
    let mut running = bench.start(bench.pattern());
    running.controller.set_live_channel(Some(click));
    running.controller.send(Message::Record(true));
    let (mut left, mut right) = (vec![0.0; 1000], vec![0.0; 1000]);
    let mut play = |messages: &[(u32, [u8; 3])]| {
        let midi: Vec<_> = messages.iter().map(|m| MidiIn { offset: m.0, data: m.1 }).collect();
        running.engine.process(&mut left, &mut right, &midi);
        let notes = running.controller.poll().notes;
        notes.iter().map(|(_, n)| (n.key, n.on, (n.tick * 25.0).round() as u32)).collect::<Vec<_>>()
    };
    let (down, up) = ([0xb0, 64, 127], [0xb0, 64, 0]);
    assert_eq!(play(&[(0, down), (100, [0x90, 60, 90]), (200, [0x80, 60, 0]), (300, [0x90, 64, 90])]), [(60, true, 100), (64, true, 300)]);
    assert_eq!(play(&[(100, [0x90, 60, 90]), (200, [0x90, 60, 0])]), [(60, false, 1100), (60, true, 1100)]);
    assert_eq!(play(&[(500, up)]), [(60, false, 2500)]);
    assert_eq!(play(&[(0, [0x80, 64, 0]), (10, [0xfe, 0, 0])]), [(64, false, 3000)]);
    assert_eq!(running.controller.shared.midi.load(std::sync::atomic::Ordering::Relaxed), 8);
}

#[test]
fn pressed_keys_are_known_and_end_with_their_channel() {
    let mut bench = Bench::new();
    let channels = [bench.click("a"), bench.click("b")];
    let mut running = bench.start(bench.pattern());
    running.controller.set_live_channel(Some(channels[0]));
    let play = |running: &mut Running, data: &[[u8; 3]]| {
        let (mut left, mut right) = (vec![0.0; 100], vec![0.0; 100]);
        let midi: Vec<_> = data.iter().map(|d| MidiIn { offset: 0, data: *d }).collect();
        running.engine.process(&mut left, &mut right, &midi);
        running.controller.shared.pressed_keys()
    };
    assert_eq!(play(&mut running, &[[0x90, 60, 90], [0x90, 100, 90]]), 1 << 60 | 1 << 100);
    assert_eq!(play(&mut running, &[[0xb0, 64, 127], [0x80, 60, 0]]), 1 << 100);
    running.controller.poll();
    running.controller.set_live_channel(Some(channels[1]));
    assert_eq!(play(&mut running, &[]), 0);
    let ended: Vec<_> = running.controller.poll().notes.iter().map(|(id, n)| (*id, n.key, n.on)).collect();
    assert_eq!(ended.len(), 2);
    assert!(ended.iter().all(|e| e.0 == channels[0] && !e.2), "{ended:?}");
}

#[test]
fn playing_can_wait_for_the_first_note() {
    let mut bench = Bench::new();
    let click = bench.click("click");
    bench.steps(click, &[0]);
    let mut running = bench.start(bench.pattern());
    running.controller.set_live_channel(Some(click));
    running.controller.send(Message::Record(true));
    running.controller.send(Message::Play(Start::FirstNote));
    let (left, _) = running.run(5000, 512);
    let is_waiting = |running: &Running| running.controller.shared.waiting.load(std::sync::atomic::Ordering::Relaxed);
    assert!(hits(&left).is_empty() && is_waiting(&running) && running.controller.shared.is_playing());
    assert_eq!(running.engine.tick(), 0.0);
    let (mut left, mut right) = (vec![0.0; 1000], vec![0.0; 1000]);
    running.engine.process(&mut left, &mut right, &[MidiIn { offset: 700, data: [0x90, 60, 127] }]);
    assert_eq!(hits(&left), [700]);
    assert!(!is_waiting(&running) && (running.engine.tick() - 300.0 / 25.0).abs() < 1e-6);
    let live = running.controller.poll().notes;
    assert!(live[0].1.recording && live[0].1.tick == 0.0, "{live:?}");
}

#[test]
fn a_first_note_that_comes_early_is_recorded() {
    let mut bench = Bench::new();
    let click = bench.click("click");
    let mut running = bench.start(bench.pattern());
    running.controller.set_live_channel(Some(click));
    running.controller.send(Message::Record(true));
    running.controller.send(Message::Play(Start::AfterOneBar));
    let bar = 16 * STEP;
    let mut recorded = Vec::new();
    let mut frame = 0;
    while frame < bar {
        let (mut left, mut right) = (vec![0.0; 1000], vec![0.0; 1000]);
        let press = |key: u8, at: usize| (frame..frame + 1000).contains(&at).then(|| MidiIn { offset: (at - frame) as u32, data: [0x90, key, 100] });
        let midi: Vec<_> = [press(50, bar / 2), press(60, bar - 1000)].into_iter().flatten().collect();
        running.engine.process(&mut left, &mut right, &midi);
        recorded.extend(running.controller.poll().notes.into_iter().map(|(_, n)| (n.key, n.recording, n.tick)));
        frame += 1000;
    }
    assert_eq!(recorded, [(50, false, 0.0), (60, true, 0.0)]);
}

#[test]
fn the_metronome_counts_in_before_the_first_step() {
    let mut bench = Bench::new();
    let click = bench.click("click");
    bench.steps(click, &[0]);
    let mut running = bench.start(bench.pattern());
    running.controller.send(Message::Play(Start::AfterOneBar));
    let bar = 16 * STEP;
    let (left, _) = running.run(bar + 100, 512);
    for beat in 0..4 {
        assert!(peak(&left[beat * 4 * STEP..beat * 4 * STEP + 200]) > 0.2, "beat {beat}");
    }
    assert!(left[bar] > 0.9 && peak(&left[bar - 2000..bar]) < 0.01);
}

#[test]
fn the_audio_callback_never_allocates() {
    let mut bench = Bench::new();
    bench.project = Project::starter();
    let channels: Vec<ChannelId> = bench.project.channels.iter().map(|c| c.id).collect();
    for channel in &channels {
        bench.steps(*channel, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
    }
    let tracks: Vec<TrackId> = bench.project.tracks.iter().map(|t| t.id).collect();
    for (i, kind) in zeststepper_dsp::DEVICES.iter().filter(|d| d.kind == zeststepper_dsp::DeviceType::Effect).enumerate() {
        bench.project.add_effect(tracks[i % tracks.len()], Device::built_in(kind.id)).unwrap();
    }
    let limited: Vec<_> = bench.project.tracks.iter().flat_map(|t| &t.slots).map(|s| s.id).step_by(3).collect();
    let pattern = bench.project.patterns[0].id;
    limited.into_iter().for_each(|id| bench.project.limit_effect(id, pattern));
    let tone = bench.sample("tone", vec![0.5; 4800]);
    let font = bench.project.add_sample("tone.sf2".into());
    let file = include_bytes!("../../dsp/tests/tone.sf2");
    bench.samples.insert(font, Arc::new(Sample::font(zeststepper_dsp::Font::read(file).unwrap())));
    for kind in zeststepper_dsp::DEVICES.iter().filter(|d| d.kind == zeststepper_dsp::DeviceType::Instrument) {
        let sample = Some(if kind.id == "soundfont" { font } else { tone });
        let device = Device::BuiltIn { kind: kind.id.into(), params: Default::default(), sample };
        let id = bench.project.add_channel(kind.name, device);
        let channel = bench.project.channel_mut(id).unwrap();
        (channel.cut, channel.also) = (1, vec![channels[0]]);
        bench.steps(id, &[0, 2, 4, 6, 8, 10, 12, 14]);
        let slide = Note { slide: true, ..Note::new(700, 200, 67) };
        let pattern = bench.project.patterns[0].id;
        let notes = bench.project.patterns[0].notes_of(id).iter().copied().chain([slide]).collect();
        bench.project.set_notes(pattern, id, notes);
    }
    let mut patch = Patch::instrument();
    for kind in ["synth", "drum", "pluck"] {
        patch.add(Device::built_in(kind), true, (0.0, 0.0)).unwrap();
    }
    for kind in ["limiter", "compressor"] {
        let id = patch.add(Device::built_in(kind), false, (0.0, 0.0)).unwrap();
        patch.insert(id, wire(2, PATCH_OUT));
        patch.connect(zeststepper_model::Wire { from: 3, to: id, key: true });
    }
    let id = bench.project.add_channel("Patch", Device::Patch(patch));
    bench.steps(id, &[0, 2, 4, 6, 8, 10, 12, 14]);
    let mode = bench.pattern();
    let mut running = bench.start(mode);
    let watch = |running: &mut Running| {
        let (mut left, mut right) = ([0.0; 512], [0.0; 512]);
        COUNT.set(0);
        WATCHED.set(true);
        for turn in 0..300u32 {
            if turn % 3 == 0 {
                let value = (turn % 7) as f32 / 6.0;
                running.controller.send(Message::Param(ParamRef::Slot(turn % 5, turn / 3 % 8, turn / 9 % 10), value * 20.0));
                running.controller.send(Message::Param(ParamRef::Channel(turn / 3 % 12, turn / 9 % 12), value * 100.0));
            }
            running.engine.process(&mut left, &mut right, &[MidiIn { offset: 3, data: [0x90, 60, 100] }]);
        }
        WATCHED.set(false);
        COUNT.get()
    };
    assert_eq!(watch(&mut running), 0);
    let master = bench.project.master().id;
    bench.project.add_effect(master, Device::built_in("reverb")).unwrap();
    bench.project.add_channel("Tone", Device::sampler(tone));
    running.controller.sync(&Arc::new(bench.project.clone()), mode, &bench.samples);
    running.controller.send(Message::Preview(Some(bench.samples[&tone].clone())));
    running.controller.set_live_channel(Some(channels[4]));
    running.controller.send(Message::Metronome(true));
    assert_eq!(watch(&mut running), 0);
}

fn two_patterns(bench: &mut Bench, channel: ChannelId) -> [zeststepper_model::PatternId; 2] {
    let first = bench.project.patterns[0].id;
    bench.steps(channel, &[0]);
    let second = bench.project.clone_pattern(first).unwrap();
    let lane = bench.project.lanes[0].id;
    for (at, id) in [first, second, second, first].into_iter().enumerate() {
        bench.project.add_clip(lane, at as u32 * TICKS_PER_STEP * 16, TICKS_PER_STEP * 16, ClipSource::Pattern(id));
    }
    [first, second]
}

fn device_with(kind: &str, values: &[(&str, f32)]) -> Device {
    let mut device = Device::built_in(kind);
    if let Device::BuiltIn { params, .. } = &mut device {
        params.extend(values.iter().map(|(name, value)| (name.to_string(), *value)));
    }
    device
}

#[test]
fn an_effect_works_only_while_its_patterns_play() {
    let mut bench = Bench::new();
    let click = bench.click("click");
    let [first, second] = two_patterns(&mut bench, click);
    let master = bench.project.master().id;
    let quiet = bench.project.add_effect(master, device_with("gain", &[("gain", -12.0)])).unwrap();
    bench.project.limit_effect(quiet, second);
    let levels = |out: &[f32]| [0, 16, 32, 48].map(|step| peak(&out[step * STEP..step * STEP + 100]));
    let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.05);
    let low = 10f32.powf(-12.0 / 20.0);
    let mut running = bench.start(PlayMode::Song);
    let heard = levels(&running.run(64 * STEP, 441).0);
    assert!(near(heard, [1.0, low, low, 1.0]), "{heard:?}");
    let exported = levels(&bench.render(PlayMode::Song));
    assert!(near(exported, [1.0, low, low, 1.0]), "{exported:?}");
    for (id, level) in [(first, 1.0), (second, low)] {
        let mut running = bench.start(PlayMode::Pattern(id));
        running.run(16 * STEP, 512);
        let heard = levels(&running.run(64 * STEP, 512).0);
        assert!(near(heard, [level; 4]), "{heard:?}");
    }
    bench.project.limit_effect(quiet, second);
    running.controller.sync(&Arc::new(bench.project.clone()), PlayMode::Song, &bench.samples);
    running.controller.send(Message::Seek(0.0));
    let heard = levels(&running.run(64 * STEP, 512).0);
    assert!(near(heard, [low; 4]), "{heard:?}");
}

#[test]
fn echoes_ring_out_after_the_pattern_of_an_effect() {
    let mut bench = Bench::new();
    let click = bench.click("click");
    let [first, _] = two_patterns(&mut bench, click);
    let pattern = bench.project.pattern_mut(first).unwrap();
    pattern.notes.get_mut(&click).unwrap()[0].start = TICKS_PER_STEP * 15;
    let master = bench.project.master().id;
    let slot = bench.project.add_effect(master, Device::built_in("reverb")).unwrap();
    bench.project.limit_effect(slot, first);
    let out = bench.start(PlayMode::Song).run(48 * STEP, 512).0;
    let after = |step: usize| peak(&out[step * STEP + 200..(step + 1) * STEP]);
    assert!(peak(&out[..15 * STEP]) < 1e-4 && after(15) > 1e-3 && after(16) > 1e-3);
    assert!(after(32) < after(16) * 0.2, "{} {}", after(32), after(16));
    assert!((out[32 * STEP] - 1.0).abs() < 0.05, "{}", out[32 * STEP]);
}

#[test]
fn an_effect_that_needs_time_keeps_its_place_when_it_is_limited() {
    let mut bench = Bench::new();
    let click = bench.click("click");
    let [_, second] = two_patterns(&mut bench, click);
    let master = bench.project.master().id;
    let own = bench.project.own_track(click).unwrap();
    bench.project.add_effect(own, Device::built_in("limiter")).unwrap();
    let limited = bench.project.add_effect(master, Device::built_in("limiter")).unwrap();
    bench.project.limit_effect(limited, second);
    let mut running = bench.start(PlayMode::Song);
    let out = running.run(64 * STEP, 512).0;
    let delay = running.engine.latency();
    assert!(delay > 0);
    assert_eq!(hits(&out), [0, 16, 32, 48].map(|step| step * STEP + delay));
}

#[test]
fn stems_add_up_to_the_mix() {
    let mut bench = Bench::new();
    let (a, b) = (bench.click("a"), bench.click("b"));
    bench.steps(a, &[0]);
    bench.steps(b, &[2]);
    let (first, second) = (bench.project.add_track("A"), bench.project.add_track("B"));
    bench.project.channel_mut(a).unwrap().track = first;
    bench.project.channel_mut(b).unwrap().track = second;
    let settings = Settings { rate: RATE, mode: bench.pattern(), start: 0.0, longest_tail: 1.0, stems: vec![first, second] };
    let mut out: std::collections::HashMap<Option<TrackId>, Vec<f32>> = Default::default();
    render(&Arc::new(bench.project.clone()), &bench.samples, &settings, None, &mut |_| true, &mut |o| {
        out.entry(o.track).or_default().extend_from_slice(o.left);
        Ok(())
    })
    .unwrap();
    assert_eq!(hits(&out[&Some(first)]), [0]);
    assert_eq!(hits(&out[&Some(second)]), [2 * STEP]);
    let sum: Vec<f32> = out[&Some(first)].iter().zip(&out[&Some(second)]).map(|(a, b)| a + b).collect();
    assert_eq!(sum, out[&None]);
}

#[test]
fn a_render_is_the_same_every_time() {
    let mut bench = Bench::new();
    bench.project = Project::starter();
    let channels: Vec<ChannelId> = bench.project.channels.iter().map(|c| c.id).collect();
    for (i, channel) in channels.iter().enumerate() {
        bench.steps(*channel, &[i, i + 5]);
    }
    assert_eq!(bench.render(bench.pattern()), bench.render(bench.pattern()));
}

#[test]
fn a_missing_plugin_host_is_an_error_and_not_a_crash() {
    let mut bench = Bench::new();
    let plugin = zeststepper_model::PluginRef {
        format: "CLAP".into(),
        uri: "none".into(),
        name: "None".into(),
        ..Default::default()
    };
    let channel = bench.project.add_channel("Plugin", Device::Plugin(plugin));
    bench.steps(channel, &[0]);
    let (left, _) = bench.start(bench.pattern()).run(4800, 256);
    assert_eq!(peak(&left), 0.0);
    let settings = Settings { rate: RATE, mode: bench.pattern(), start: 0.0, longest_tail: 1.0, stems: vec![] };
    let project = Arc::new(bench.project.clone());
    let result = render(&project, &bench.samples, &settings, None, &mut |_| true, &mut |_| Ok(()));
    assert!(result.unwrap_err().contains("None"));
}

#[test]
fn channels_cut_each_other_and_play_along() {
    let mut bench = Bench::new();
    let long = bench.sample("long", vec![0.9; 40_000]);
    let open = bench.project.add_channel("open", Device::sampler(long));
    let closed = bench.click("closed");
    bench.steps(open, &[0]);
    bench.steps(closed, &[2]);
    let level = |bench: &Bench| bench.start(bench.pattern()).run(4 * STEP, 512).0[3 * STEP].abs();
    assert!(level(&bench) > 0.2);
    for id in [open, closed] {
        bench.project.channel_mut(id).unwrap().cut = 1;
    }
    let cut = bench.start(bench.pattern()).run(4 * STEP, 512).0;
    assert!(cut[2 * STEP - 1].abs() > 0.2 && cut[3 * STEP] == 0.0);
    let lead = bench.project.add_channel("lead", Device::built_in("drum"));
    let silent = bench.start(PlayMode::Song).engine.is_playing();
    assert!(!silent);
    bench.project.channel_mut(lead).unwrap().also = vec![closed];
    bench.project.channel_mut(lead).unwrap().mute = true;
    bench.project.channel_mut(open).unwrap().mute = true;
    bench.steps(lead, &[8]);
    let out = bench.start(bench.pattern()).run(16 * STEP, 512).0;
    assert_eq!(hits(&out), [2 * STEP, 8 * STEP]);
    let mut running = bench.start(bench.pattern());
    running.controller.send(Message::Stop);
    running.controller.send(Message::NoteOn { channel: 2, key: 60, velocity: 1.0 });
    assert_eq!(hits(&running.run(2048, 512).0), [0]);
    running.controller.send(Message::NoteOff { channel: 2, key: 60 });
    running.run(512, 512);
    assert_eq!(running.controller.shared.voices.load(Relaxed), 0);
}

#[test]
fn a_slide_note_moves_the_held_note_and_starts_none() {
    let mut bench = Bench::new();
    let synth = bench.project.add_channel("bass", Device::built_in("synth"));
    if let Device::BuiltIn { params, .. } = &mut bench.project.channel_mut(synth).unwrap().device {
        params.extend([("wave_a", 3.0), ("mix", 0.0), ("cutoff", 20_000.0), ("filter_env", 0.0), ("sustain", 100.0)].map(|(k, v)| (k.to_string(), v)));
    }
    let pattern = bench.project.patterns[0].id;
    let slide = Note { slide: true, ..Note::new(960, 480, 72) };
    bench.project.set_notes(pattern, synth, vec![Note::new(0, 2880, 60), slide]);
    let mut running = bench.start(bench.pattern());
    let out = running.run(12 * STEP, 512).0;
    let crossings = |from: usize, steps: usize| {
        let part = &out[from * STEP..(from + steps) * STEP];
        part.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32 * RATE / part.len() as f32
    };
    assert!((crossings(1, 3) - 261.6).abs() < 4.0, "{}", crossings(1, 3));
    assert!((crossings(7, 3) - 523.3).abs() < 4.0, "{}", crossings(7, 3));
    assert_eq!(running.controller.shared.voices.load(Relaxed), 1);
}

#[test]
fn a_channel_plays_chords_as_steps_and_echoes_them() {
    let mut bench = Bench::new();
    let click = bench.click("a");
    bench.project.channel_mut(click).unwrap().arp = Arp { order: Order::Up, ..Arp::default() };
    let pattern = bench.project.patterns[0].id;
    let chord = [60, 64].map(|key| Note { velocity: 1.0, ..Note::new(0, TICKS_PER_STEP * 3, key) });
    bench.project.set_notes(pattern, click, chord.to_vec());
    assert_eq!(hits(&bench.start(bench.pattern()).run(8 * STEP, 512).0), [0, STEP, 2 * STEP]);
    let mut running = bench.start(bench.pattern());
    running.controller.send(Message::Stop);
    running.run(700, 512);
    running.controller.send(Message::NoteOn { channel: 0, key: 60, velocity: 1.0 });
    assert_eq!(hits(&running.run(STEP * 2 + 100, 512).0), [0, STEP, 2 * STEP]);
    running.controller.send(Message::NoteOff { channel: 0, key: 60 });
    running.run(STEP, 512);
    assert_eq!(peak(&running.run(STEP * 2, 512).0), 0.0);
    let channel = bench.project.channel_mut(click).unwrap();
    (channel.arp, channel.echo) = (Arp::default(), Echo { count: 2, time: TICKS_PER_STEP * 7, level: 0.9, keys: 0 });
    bench.project.set_notes(pattern, click, vec![Note { velocity: 1.0, ..Note::step(4) }]);
    assert_eq!(hits(&bench.start(bench.pattern()).run(16 * STEP, 512).0), [2 * STEP, 4 * STEP, 11 * STEP]);
}

#[test]
fn a_note_with_a_chance_plays_some_of_the_time() {
    let mut bench = Bench::new();
    let click = bench.click("a");
    bench.steps(click, &(0..16).collect::<Vec<_>>());
    let pattern = bench.project.patterns[0].id;
    let notes: Vec<Note> = bench.project.patterns[0].notes_of(click).iter().map(|n| Note { chance: 0.5, ..*n }).collect();
    bench.project.set_notes(pattern, click, notes);
    let first = hits(&bench.start(bench.pattern()).run(64 * STEP, 512).0);
    assert!((20..44).contains(&first.len()), "{}", first.len());
    assert_eq!(first, hits(&bench.start(bench.pattern()).run(64 * STEP, 512).0));
}

#[test]
fn a_pattern_can_hold_its_own_automation() {
    let mut bench = Bench::new();
    let flat = bench.sample("flat", vec![0.5; 200_000]);
    let channel = bench.project.add_channel("flat", Device::sampler(flat));
    bench.steps(channel, &[0]);
    let target = ParamTarget { owner: ParamOwner::ChannelMix(channel), param: "volume".into() };
    let id = bench.project.add_automation("Volume", target, 1.0, TICKS_PER_STEP * 8);
    let mut moves = bench.project.automations.pop().unwrap();
    Arc::make_mut(&mut moves).points[1].value = 0.0;
    assert_eq!(moves.id, id);
    let pattern = bench.project.patterns[0].id;
    bench.project.pattern_mut(pattern).unwrap().notes.get_mut(&channel).unwrap()[0].length = TICKS_PER_STEP * 16;
    bench.project.pattern_mut(pattern).unwrap().moves.push(moves);
    let source = ClipSource::Pattern(pattern);
    bench.project.add_clip(bench.project.lanes[0].id, 0, TICKS_PER_STEP * 32, source);
    for mode in [bench.pattern(), PlayMode::Song] {
        let out = bench.start(mode).run(32 * STEP, 512).0;
        assert!(out[STEP / 2] > 0.25 && peak(&out[9 * STEP..15 * STEP]) < 0.01 && out[16 * STEP + STEP / 2] > 0.25);
    }
}

#[test]
fn the_values_of_a_note_move_any_knob() {
    let mut bench = Bench::new();
    let flat = bench.sample("flat", vec![0.5; 200_000]);
    let heard = bench.project.add_channel("flat", Device::sampler(flat));
    let lead = bench.project.add_channel("lead", Device::built_in("drum"));
    bench.project.channel_mut(lead).unwrap().mute = true;
    let pattern = bench.project.patterns[0].id;
    bench.project.set_notes(pattern, heard, vec![Note::new(0, 3840, 60)]);
    let note = |step: u32, x: f32, velocity: f32| Note { x, velocity, ..Note::new(step * TICKS_PER_STEP + 7, 60, 60) };
    bench.project.set_notes(pattern, lead, vec![note(4, 1.0, 0.5), note(8, -1.0, 1.0)]);
    let target = ParamTarget { owner: ParamOwner::Track(bench.project.channel(heard).unwrap().track), param: "volume".into() };
    let source = |value| Source::Note { channel: lead, value, glide: 0.0 };
    let id = bench.project.add_modulator(target, source(NoteValue::X));
    bench.project.modulators[0].depth = 1.0;
    let out = bench.start(bench.pattern()).run(16 * STEP, 512).0;
    let at = |step: usize| out[step * STEP + STEP / 2].abs();
    assert!(at(6) > at(2) * 1.2 && at(10) < 1e-3, "{} {} {}", at(2), at(6), at(10));
    let place = 8 * STEP + 7 * STEP / TICKS_PER_STEP as usize;
    assert!((out[place - 1].abs() - at(6)).abs() < 1e-4 && out[place + 1000].abs() < at(6) * 0.2);
    let modulator = bench.project.modulators.iter_mut().find(|m| m.id == id).unwrap();
    (modulator.source, modulator.depth) = (source(NoteValue::Velocity), -0.4);
    let out = bench.start(bench.pattern()).run(16 * STEP, 512).0;
    let at = |step: usize| out[step * STEP + STEP / 2].abs();
    assert!(at(2) > at(6) * 1.05 && at(6) > at(10) * 1.05, "{} {} {}", at(2), at(6), at(10));
}

#[test]
fn modulators_move_a_knob_around_its_place() {
    let mut bench = Bench::new();
    let flat = bench.sample("flat", vec![0.5; 200_000]);
    let channel = bench.project.add_channel("flat", Device::sampler(flat));
    bench.steps(channel, &[0]);
    let pattern = bench.project.patterns[0].id;
    bench.project.pattern_mut(pattern).unwrap().notes.get_mut(&channel).unwrap()[0].length = TICKS_PER_STEP * 16;
    let target = ParamTarget { owner: ParamOwner::ChannelMix(channel), param: "volume".into() };
    let lfo = Source::Lfo { wave: Wave::Square, quarters: 2.0, phase: 0.0, skew: 0.5 };
    let id = bench.project.add_modulator(target, lfo);
    bench.project.modulators[0].depth = -1.0;
    let mut running = bench.start(bench.pattern());
    let out = running.run(8 * STEP, 512).0;
    assert!(peak(&out[STEP..3 * STEP]) < 0.01 && out[6 * STEP] > 0.3, "{} {}", peak(&out[STEP..3 * STEP]), out[6 * STEP]);
    bench.project.modulators[0].on = false;
    running.controller.sync(&Arc::new(bench.project.clone()), bench.pattern(), &bench.samples);
    let out = running.run(8 * STEP, 512).0;
    assert!((out[6 * STEP] - out[2 * STEP]).abs() < 1e-3 && out[2 * STEP] > 0.1);
    let track = bench.project.add_track("Flat");
    let master = bench.project.master().id;
    bench.project.channel_mut(channel).unwrap().track = track;
    bench.project.modulators.clear();
    let target = ParamTarget { owner: ParamOwner::Track(master), param: "volume".into() };
    assert!(bench.project.add_modulator(target, Source::Follow { track, attack: 0.001, release: 0.1 }) != id);
    bench.project.modulators[0].depth = -2.0;
    assert!(bench.start(bench.pattern()).run(8 * STEP, 512).0[4 * STEP..].iter().all(|x| x.abs() < 0.2));
}

#[test]
fn a_send_can_leave_before_the_fader() {
    let mut bench = Bench::new();
    let click = bench.click("a");
    bench.steps(click, &[0]);
    let (from, to) = (bench.project.add_track("From"), bench.project.add_track("To"));
    bench.project.channel_mut(click).unwrap().track = from;
    bench.project.track_mut(from).unwrap().volume = 0.0;
    bench.project.set_send(from, to, Some(1.0));
    assert_eq!(peak(&bench.start(bench.pattern()).run(512, 512).0), 0.0);
    bench.project.track_mut(from).unwrap().sends[1].before = true;
    assert!(peak(&bench.start(bench.pattern()).run(512, 512).0) > 0.5);
    bench.project.track_mut(from).unwrap().mute = true;
    let mut running = bench.start(bench.pattern());
    running.run(4800, 512);
    assert_eq!(peak(&running.run(16 * STEP, 512).0), 0.0);
}

#[test]
fn overlapping_audio_can_be_crossfaded() {
    let mut bench = Bench::new();
    let flat = bench.sample("flat", vec![0.5; 200_000]);
    let (lane, master) = (bench.project.lanes[0].id, bench.project.master().id);
    for start in [0, 8] {
        bench.project.add_clip(lane, TICKS_PER_STEP * start, TICKS_PER_STEP * 12, ClipSource::audio(flat, master));
    }
    let middle = |bench: &Bench| bench.start(PlayMode::Song).run(20 * STEP, 512).0[10 * STEP];
    assert!((middle(&bench) - 1.0).abs() < 1e-3);
    bench.project.crossfade = true;
    assert!((middle(&bench) - 0.707).abs() < 1e-2, "{}", middle(&bench));
}

#[test]
fn the_metronome_follows_the_meter_and_the_focus_is_heard() {
    let mut bench = Bench::new();
    let click = bench.click("a");
    bench.steps(click, &[0]);
    let source = ClipSource::Pattern(bench.project.patterns[0].id);
    bench.project.add_clip(bench.project.lanes[0].id, 0, 960 * 8, source);
    bench.project.meters = vec![MeterChange { tick: 3840, meter: Meter::new(3, 4) }];
    let mut running = bench.start(PlayMode::Song);
    running.run(3 * 24_000 + 24_000 + 1000, 512);
    assert_eq!(running.controller.shared.beats.load(Relaxed), 3);
    let master = bench.project.master().id;
    let slot = bench.project.add_effect(master, Device::built_in("gain")).unwrap();
    let mut running = bench.start(PlayMode::Song);
    while running.controller.tap.pop().is_ok() {}
    running.controller.focus(Some((master, Some(slot))));
    running.controller.send(Message::Seek(0.0));
    let out = running.run(512, 512).0;
    let heard: Vec<[f32; 4]> = std::iter::from_fn(|| running.controller.tap.pop().ok()).collect();
    assert_eq!(heard.len(), 512);
    assert!(peak(&out) > 0.5 && heard.iter().zip(&out).all(|(h, x)| h[0] == *x && h[2] == *x));
}

#[test]
fn a_mixer_track_has_its_own_input_and_output() {
    let mut bench = Bench::new();
    let track = bench.project.add_track("Voice");
    let other = bench.project.add_track("Other");
    let set = |p: &mut Project, on: bool| {
        let track = p.track_mut(track).unwrap();
        (track.takes_in, track.gives_out, track.volume) = (on, on, 0.5);
    };
    set(&mut bench.project, true);
    let mut run = bench.start(bench.pattern());
    run.run(700, 700);
    let step = |run: &mut Running| {
        let ports = run.engine.track_ports(track.0).unwrap();
        ports.input.as_mut().unwrap().iter_mut().for_each(|side| side[..700].fill(0.8));
        run.run(700, 700)
    };
    step(&mut run);
    let (left, _) = step(&mut run);
    assert!(left.iter().all(|x| (x - 0.2).abs() < 1e-4), "{:?}", &left[..4]);
    let out = run.engine.track_ports(track.0).unwrap().output.as_ref().unwrap();
    assert!(out[1][..700].iter().all(|x| (x - 0.2).abs() < 1e-4));
    assert!(run.engine.track_ports(other.0).is_none());
    let mut changed = bench.project.clone();
    changed.add_effect(other, Device::built_in("delay"));
    run.controller.sync(&Arc::new(changed), bench.pattern(), &bench.samples);
    let (left, _) = run.run(700, 700);
    assert!(left.iter().all(|x| (x - 0.2).abs() < 1e-4), "an edit keeps the input");
    set(&mut bench.project, false);
    run.controller.sync(&Arc::new(bench.project.clone()), bench.pattern(), &bench.samples);
    let (left, _) = run.run(700, 700);
    assert!(peak(&left) == 0.0 && run.engine.track_ports(track.0).is_none());
}

#[test]
fn a_frozen_track_plays_its_recording_in_the_song_only() {
    let mut bench = Bench::new();
    let channel = bench.click("click");
    let track = bench.project.add_track("Clicks");
    bench.project.channel_mut(channel).unwrap().track = track;
    bench.steps(channel, &[0]);
    let PlayMode::Pattern(pattern) = bench.pattern() else { unreachable!() };
    let lane = bench.project.lanes[0].id;
    bench.project.add_clip(lane, 0, 3840, ClipSource::Pattern(pattern));
    let mut data = vec![0.0; STEP * 8];
    data[STEP * 2] = 1.0;
    let sample = bench.sample("frozen", data);
    let live = hits(&bench.start(PlayMode::Song).run(STEP * 6, 256).0);
    bench.project.freeze(track, Some(sample));
    let mut run = bench.start(PlayMode::Song);
    let frozen = hits(&run.run(STEP * 6, 256).0);
    assert_eq!((live, frozen), (vec![0], vec![STEP * 2]));
    let pattern = hits(&bench.start(bench.pattern()).run(STEP * 6, 256).0);
    assert_eq!(pattern, [0]);
    assert_eq!(hits(&bench.render(PlayMode::Song)), [0], "an export plays the devices");
}

#[test]
fn stems_stay_in_line_when_another_track_is_late() {
    let mut bench = Bench::new();
    let channel = bench.click("click");
    let (track, late) = (bench.project.add_track("Clicks"), bench.project.add_track("Late"));
    bench.project.channel_mut(channel).unwrap().track = track;
    bench.project.add_effect(late, Device::built_in("limiter"));
    let master = bench.project.master().id;
    bench.project.add_effect(master, Device::built_in("limiter"));
    bench.steps(channel, &[1]);
    let settings = Settings { rate: RATE, mode: bench.pattern(), start: 0.0, longest_tail: 0.1, stems: vec![track] };
    let mut stem = Vec::new();
    render(&Arc::new(bench.project.clone()), &bench.samples, &settings, None, &mut |_| true, &mut |out| {
        if out.track == Some(track) {
            stem.extend_from_slice(out.left);
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(hits(&stem)[0], STEP);
}

fn wire(from: u32, to: u32) -> zeststepper_model::Wire {
    zeststepper_model::Wire { from, to, key: false }
}

#[test]
fn a_patch_of_one_instrument_sounds_like_the_instrument() {
    for kind in ["drum", "synth"] {
        let mut bench = Bench::new();
        let channel = bench.project.add_channel("Plain", Device::built_in(kind));
        bench.steps(channel, &[0, 3, 4, 5, 9]);
        let plain = bench.render(bench.pattern());
        let mut patch = Patch::instrument();
        patch.add(Device::built_in(kind), true, (0.0, 0.0)).unwrap();
        bench.project.channel_mut(channel).unwrap().device = Device::Patch(patch);
        let patched = bench.render(bench.pattern());
        assert!(peak(&plain) > 0.05 && plain.len() == patched.len());
        assert!(plain.iter().zip(&patched).all(|(a, b)| (a - b).abs() < 1e-6), "{kind}");
    }
}

#[test]
fn parts_split_the_keys_and_stay_in_line_behind_a_late_effect() {
    let mut bench = Bench::new();
    let mut data = vec![0.0; 64];
    data[0] = 1.0;
    let click = bench.sample("click", data);
    let mut patch = Patch::instrument();
    let low = patch.add(Device::sampler(click), true, (0.0, 0.0)).unwrap();
    let high = patch.add(Device::sampler(click), true, (0.0, 0.0)).unwrap();
    let late = patch.add(Device::built_in("limiter"), false, (0.0, 0.0)).unwrap();
    patch.insert(late, wire(low, PATCH_OUT));
    (patch.part_mut(low).unwrap().mix.high, patch.part_mut(high).unwrap().mix.low) = (59.0, 60.0);
    (patch.part_mut(low).unwrap().mix.pan, patch.part_mut(high).unwrap().mix.pan) = (-1.0, 1.0);
    let channel = bench.project.add_channel("Patch", Device::Patch(patch));
    bench.project.channel_mut(channel).unwrap().volume = 1.0;
    let pattern = bench.project.patterns[0].id;
    let note = |start, key| Note { velocity: 1.0, ..Note::new(start * TICKS_PER_STEP, TICKS_PER_STEP, key) };
    bench.project.set_notes(pattern, channel, vec![note(1, 60), note(2, 59), note(3, 59), note(3, 60)]);
    let mut running = bench.start(bench.pattern());
    let (left, right) = running.run(5 * STEP, 256);
    let delay = running.engine.latency();
    assert!(delay > 0);
    let starts = |data: &[f32]| data.iter().enumerate().filter(|(_, x)| x.abs() > 0.4).map(|(i, _)| i).collect::<Vec<_>>();
    assert_eq!(starts(&left), [2 * STEP + delay, 3 * STEP + delay]);
    assert_eq!(starts(&right), [STEP + delay, 3 * STEP + delay]);
}

#[test]
fn an_effect_patch_mixes_its_ways_and_its_knobs_are_automated() {
    let mut bench = Bench::new();
    let flat = bench.sample("flat", vec![0.25; 200_000]);
    let channel = bench.project.add_channel("flat", Device::sampler(flat));
    bench.steps(channel, &[0]);
    let pattern = bench.project.patterns[0].id;
    bench.project.pattern_mut(pattern).unwrap().notes.get_mut(&channel).unwrap()[0].length = TICKS_PER_STEP * 16;
    let master = bench.project.master().id;
    let slot = bench.project.add_effect(master, Device::Patch(Patch::effect())).unwrap();
    let level = |bench: &Bench| bench.start(bench.pattern()).run(4 * STEP, 512).0[3 * STEP];
    let plain = level(&bench);
    let change = |bench: &mut Bench, change: &dyn Fn(&mut Patch)| {
        let Device::Patch(patch) = &mut bench.project.slot_mut(slot).unwrap().device else { panic!() };
        change(patch);
    };
    change(&mut bench, &|patch| {
        let gain = patch.add(Device::built_in("gain"), false, (0.0, 0.0)).unwrap();
        assert!(patch.connect(wire(PATCH_IN, gain)) && patch.connect(wire(gain, PATCH_OUT)));
    });
    assert!((level(&bench) - plain * 2.0).abs() < 1e-4, "{plain} {}", level(&bench));
    change(&mut bench, &|patch| patch.parts[0].mix.level = 0.5);
    assert!((level(&bench) - plain * 1.25).abs() < 1e-4);
    let target = ParamTarget { owner: ParamOwner::Slot(slot), param: "2:@level".into() };
    bench.project.add_modulator(target, Source::Lfo { wave: Wave::Square, quarters: 64.0, phase: 0.0, skew: 0.5 });
    bench.project.modulators[0].depth = -1.0;
    let low = level(&bench);
    bench.project.modulators[0].source = Source::Lfo { wave: Wave::Square, quarters: 64.0, phase: 0.5, skew: 0.5 };
    let high = level(&bench);
    assert!((low.min(high) - plain).abs() < 1e-3 && low.max(high) > plain * 1.8, "{low} {high}");
}

#[test]
fn muted_notes_are_silent_and_a_channel_repeats_its_first_steps() {
    let mut bench = Bench::new();
    let (three, all) = (bench.click("three"), bench.click("all"));
    bench.steps(three, &[0, 1, 5]);
    bench.steps(all, &[2, 4]);
    let pattern = bench.project.patterns[0].id;
    bench.project.set_steps(pattern, 8);
    bench.project.set_repeat(pattern, three, Some(3));
    bench.project.pattern_mut(pattern).unwrap().notes.get_mut(&all).unwrap()[1].mute = true;
    bench.project.channel_mut(all).unwrap().pan = 1.0;
    bench.project.channel_mut(three).unwrap().pan = -1.0;
    let (left, right) = bench.start(bench.pattern()).run(8 * STEP, 256);
    let steps = |data: &[f32]| (0..8).filter(|s| data[s * STEP].abs() > 0.3).collect::<Vec<_>>();
    assert_eq!((steps(&left), steps(&right)), (vec![0, 1, 3, 4, 6, 7], vec![2]));
    bench.project.set_repeat(pattern, three, Some(8));
    assert!(bench.project.patterns[0].repeats.is_empty());
}

#[test]
fn a_midi_channel_sends_its_notes_at_the_right_time_and_ends_them() {
    let mut bench = Bench::new();
    let id = bench.project.add_channel("Hardware", Device::built_in("midi"));
    bench.steps(id, &[0, 3]);
    let mut running = bench.start(bench.pattern());
    let gather = |running: &mut Running, blocks: usize| {
        let mut sent = Vec::new();
        for block in 0..blocks {
            running.engine.process(&mut [0.0; 1024], &mut [0.0; 1024], &[]);
            sent.extend(running.engine.sent_midi().iter().map(|m| (block * 1024 + m.offset as usize, m.data)));
        }
        sent
    };
    let sent = gather(&mut running, 19);
    let ons: Vec<usize> = sent.iter().filter(|m| m.1[0] == 0x90).map(|m| m.0).collect();
    let offs: Vec<usize> = sent.iter().filter(|m| m.1[0] == 0x80).map(|m| m.0).collect();
    assert_eq!((ons, offs.len(), offs[0] < 3 * STEP), (vec![0, 3 * STEP], 1, true));
    bench.project.channels.clear();
    running.controller.sync(&Arc::new(bench.project.clone()), bench.pattern(), &bench.samples);
    let sent = gather(&mut running, 1);
    assert!(sent.iter().any(|m| m.1 == [0x80, 60, 0]) && sent.iter().any(|m| m.1 == [0xb0, 123, 0]), "{sent:?}");
}

#[test]
fn pads_answer_to_velocity_and_choke_each_other() {
    let mut bench = Bench::new();
    let long = bench.sample("long", vec![0.5; 40_000]);
    let loud = bench.sample("loud", vec![-0.5; 40_000]);
    let click = bench.sample("click", vec![0.25; 64]);
    let mut patch = Patch::instrument();
    for (key, sample, soft, high, choke) in [(46.0, long, 0.0, 63.0, 1.0), (46.0, loud, 64.0, 127.0, 1.0), (42.0, click, 0.0, 127.0, 1.0), (40.0, click, 0.0, 127.0, 0.0)] {
        let device = Device::BuiltIn { kind: "sampler".into(), params: Default::default(), sample: Some(sample) };
        let id = patch.add(device, true, (0.0, 0.0)).unwrap();
        let mix = &mut patch.part_mut(id).unwrap().mix;
        (mix.low, mix.high, mix.keys, mix.soft, mix.loud, mix.choke) = (key, key, 60.0 - key, soft, high, choke);
    }
    let channel = bench.project.add_channel("Pads", Device::Patch(patch));
    bench.project.channel_mut(channel).unwrap().volume = 1.0;
    let pattern = bench.project.patterns[0].id;
    let note = |step: u32, key: u8, velocity: f32| Note { velocity, ..Note::new(step * 240, 240, key) };
    bench.project.set_notes(pattern, channel, vec![note(0, 46, 0.3), note(2, 42, 1.0), note(4, 46, 0.9), note(6, 40, 1.0)]);
    let (left, _) = bench.start(bench.pattern()).run(8 * STEP, 256);
    let at = |step: f32| left[(step * STEP as f32) as usize];
    assert!(at(1.5) > 0.05 && at(2.5).abs() < 1e-3, "{} {}", at(1.5), at(2.5));
    assert!(at(4.5) < -0.05 && at(6.5) < -0.05, "{} {}", at(4.5), at(6.5));
}

fn busy() -> Bench {
    let mut bench = Bench::new();
    bench.project = Project::starter();
    let tone = bench.sample("tone", (0..9600).map(|i| (i as f32 * 0.06).sin() * 0.5).collect());
    let first: Vec<TrackId> = bench.project.tracks.iter().map(|t| t.id).collect();
    let mut tracks: Vec<TrackId> = (0..12).map(|i| bench.project.add_track(&format!("Bus {i}"))).collect();
    for i in 0..tracks.len() {
        bench.project.set_send(tracks[i], tracks[(i + 5).max(9) % 12], Some(0.5));
        bench.project.track_mut(tracks[i]).unwrap().sends[0].before = i % 3 == 0;
    }
    tracks.extend(&first[1..]);
    let pattern = bench.project.patterns[0].id;
    let kinds = |wanted| zeststepper_dsp::DEVICES.iter().filter(move |d| d.kind == wanted);
    for (i, kind) in kinds(zeststepper_dsp::DeviceType::Effect).enumerate() {
        let slot = bench.project.add_effect(tracks[i % tracks.len()], Device::built_in(kind.id)).unwrap();
        bench.project.set_sidechain(slot, Some(tracks[(i + 7) % tracks.len()]));
    }
    for (i, kind) in kinds(zeststepper_dsp::DeviceType::Instrument).filter(|d| d.id != "soundfont" && d.id != "sfz").enumerate() {
        let id = bench.project.add_channel(kind.name, Device::BuiltIn { kind: kind.id.into(), params: Default::default(), sample: Some(tone) });
        bench.steps(id, &[i % 16, (i * 3) % 16, (i * 7 + 2) % 16]);
        let channel = bench.project.channel_mut(id).unwrap();
        (channel.track, channel.cut) = (tracks[i % 12], (i % 4) as u8);
    }
    let lane = bench.project.lanes[0].id;
    bench.project.add_clip(lane, 0, 7680, ClipSource::Pattern(pattern));
    for i in 0..6 {
        let source = ClipSource::audio(tone, tracks[i * 2]);
        bench.project.add_clip(bench.project.lanes[1 + i % 2].id, i as u32 * 700, 900, source);
    }
    bench
}

#[test]
fn an_input_can_be_recorded_without_being_heard() {
    let mut bench = Bench::new();
    let track = bench.project.add_track("Voice");
    bench.project.track_mut(track).unwrap().takes_in = true;
    let level = |bench: &Bench| {
        let mut running = bench.start(bench.pattern());
        running.run(256, 256);
        let input = running.engine.track_ports(track.0).unwrap().input.as_mut().unwrap();
        input.iter_mut().for_each(|side| side[..4096].fill(0.5));
        peak(&running.run(4096, 256).0)
    };
    assert!(level(&bench) > 0.3);
    bench.project.track_mut(track).unwrap().quiet_in = true;
    assert_eq!(level(&bench), 0.0);
}

#[test]
fn several_threads_give_the_same_sound_as_one() {
    let bench = busy();
    for mode in [bench.pattern(), PlayMode::Song] {
        let alone = bench.start(mode).run(24 * STEP, 441);
        let mut running = bench.start(mode);
        running.controller.send(Message::ShareAbove(0.0));
        let crew = running.engine.crew().clone();
        let _threads = crew.start(3);
        while crew.helpers() < 3 {
            std::thread::yield_now();
        }
        assert!(peak(&alone.0) > 0.1);
        assert!(running.run(24 * STEP, 441) == alone);
    }
}

fn plain_synth(bench: &mut Bench, name: &str, changes: &[(&str, f32)]) -> ChannelId {
    let id = bench.project.add_channel(name, Device::built_in("synth"));
    if let Device::BuiltIn { params, .. } = &mut bench.project.channel_mut(id).unwrap().device {
        let plain = [("wave_a", 3.0), ("mix", 0.0), ("cutoff", 20_000.0), ("filter_env", 0.0), ("sustain", 100.0)];
        params.extend(plain.iter().chain(changes).map(|(k, v)| (k.to_string(), *v)));
    }
    id
}

fn pitch(part: &[f32]) -> f32 {
    part.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32 * RATE / part.len() as f32
}

#[test]
fn a_channel_takes_its_own_keys_and_moves_them() {
    let mut bench = Bench::new();
    let low = plain_synth(&mut bench, "low", &[]);
    let high = plain_synth(&mut bench, "high", &[]);
    bench.project.channel_mut(low).unwrap().zone = Zone { high: 59, ..Zone::default() };
    let upper = bench.project.channel_mut(high).unwrap();
    upper.zone = Zone { low: 60, shift: 12, ..Zone::default() };
    bench.project.channel_mut(low).unwrap().also = vec![high];
    let pattern = bench.project.patterns[0].id;
    bench.project.set_notes(pattern, low, vec![Note::new(0, 960, 48), Note::new(1920, 960, 72)]);
    let out = bench.start(bench.pattern()).run(12 * STEP, 512).0;
    let first = pitch(&out[STEP..3 * STEP]);
    let second = pitch(&out[9 * STEP..11 * STEP]);
    assert!((first - 130.8).abs() < 4.0, "{first}");
    assert!((second - 1046.5).abs() < 8.0, "{second}");
}

#[test]
fn a_note_brings_its_own_release_and_filter() {
    let mut bench = Bench::new();
    let synth = plain_synth(&mut bench, "lead", &[("wave_a", 0.0), ("cutoff", 700.0), ("release", 60.0)]);
    let pattern = bench.project.patterns[0].id;
    let play = |bench: &mut Bench, note: Note| {
        bench.project.set_notes(pattern, synth, vec![note]);
        bench.start(bench.pattern()).run(8 * STEP, 512).0
    };
    let bright = |out: &[f32]| {
        let part = &out[STEP..3 * STEP];
        let sum = |f: &dyn Fn(&[f32]) -> f32| part.windows(2).map(f).sum::<f32>();
        sum(&|w| (w[1] - w[0]).powi(2)) / sum(&|w| w[0].powi(2))
    };
    let note = Note::new(0, 960, 48);
    let plain = play(&mut bench, note);
    let open = play(&mut bench, Note { cutoff: 0.8, ..note });
    let shut = play(&mut bench, Note { cutoff: -0.8, ..note });
    assert!(bright(&open) > bright(&plain) * 1.5, "{} {}", bright(&open), bright(&plain));
    assert!(bright(&shut) < bright(&plain) * 0.7, "{} {}", bright(&shut), bright(&plain));
    let tail = |out: &[f32]| peak(&out[5 * STEP..6 * STEP]);
    let long = play(&mut bench, Note { release: 0.9, ..note });
    assert!(tail(&long) > tail(&plain) * 4.0 + 0.01, "{} {}", tail(&long), tail(&plain));
    bench.project.channel_mut(synth).unwrap().echo = Echo { count: 1, time: 960, level: 1.0, keys: 0 };
    let echoed = |out: &[f32]| bright(&out[4 * STEP..]);
    let (dull, open) = (play(&mut bench, note), play(&mut bench, Note { cutoff: 0.8, ..note }));
    assert!(echoed(&open) > echoed(&dull) * 1.5, "{} {}", echoed(&open), echoed(&dull));
}

struct Loop {
    late: std::collections::VecDeque<f32>,
}

impl Loop {
    fn new(extra: usize) -> Self {
        Self { late: std::iter::repeat_n(0.0, extra).collect() }
    }

    fn run(&mut self, running: &mut Running, slot: u64, frames: usize, size: usize) -> Vec<f32> {
        let mut all = Vec::new();
        let mut back = vec![0.0; size];
        running.engine.process(&mut [], &mut [], &[]);
        for _ in 0..frames / size {
            let (mut left, mut right) = (vec![0.0; size], vec![0.0; size]);
            running.engine.insert(slot).unwrap().hear(&back, &back, true);
            running.engine.process(&mut left, &mut right, &[]);
            self.late.extend(&running.engine.insert(slot).unwrap().send[0][..size]);
            back = self.late.drain(..size).map(|x| -x).collect();
            all.extend(left);
        }
        all
    }
}

#[test]
fn an_external_insert_is_measured_and_lined_up_with_the_other_tracks() {
    let mut bench = Bench::new();
    let (outside, plain) = (bench.click("outside"), bench.click("plain"));
    bench.steps(outside, &[4]);
    bench.steps(plain, &[4, 8]);
    let track = bench.project.add_track("Outside");
    bench.project.channel_mut(outside).unwrap().track = track;
    let slot = bench.project.add_effect(track, Device::built_in("insert")).unwrap();
    let mut running = bench.start(bench.pattern());
    running.controller.send(Message::Stop);
    running.controller.measure(slot);
    let mut path = Loop::new(100);
    path.run(&mut running, slot.0, 120_000, 512);
    assert_eq!(running.controller.poll().round_trips, [(slot, Some(612))]);

    let Device::BuiltIn { params, .. } = &mut bench.project.slot_mut(slot).unwrap().device else { panic!("built in") };
    params.insert("delay".into(), 612.0);
    let mut running = bench.start(bench.pattern());
    let sound = Loop::new(100).run(&mut running, slot.0, STEP * 9 + 2000, 512);
    let at = |step: usize| sound[STEP * step + 612];
    assert!(at(8) > 0.5, "the plain track is held back by the round trip: {}", at(8));
    assert!(at(4).abs() < 0.05, "the turned sound of the insert meets the plain one: {}", at(4));

    running.engine.insert(slot.0).unwrap().hear(&[], &[], false);
    running.controller.measure(slot);
    let (mut left, mut right) = ([0.0; 512], [0.0; 512]);
    for _ in 0..240 {
        running.engine.insert(slot.0).unwrap().hear(&[0.0; 512], &[0.0; 512], false);
        running.engine.process(&mut left, &mut right, &[]);
    }
    assert_eq!(running.controller.poll().round_trips, [(slot, None)]);
    let offline = bench.render(bench.pattern());
    assert!(offline[STEP * 4] > 0.9, "an export goes past the insert");
}

#[test]
fn an_insert_without_a_way_back_does_not_change_the_sound() {
    let mut bench = Bench::new();
    let channel = bench.click("click");
    bench.steps(channel, &[1]);
    let track = bench.project.channels[0].track;
    let slot = bench.project.add_effect(track, Device::built_in("insert")).unwrap();
    let mut running = bench.start(bench.pattern());
    let (left, _) = running.run(STEP * 2, 512);
    assert_eq!(hits(&left), [STEP]);
    assert!(running.engine.insert(slot.0).unwrap().send[0].iter().all(|x| x.is_finite()));
}
