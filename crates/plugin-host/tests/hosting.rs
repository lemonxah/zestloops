use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use zest_host_ipc::{CatalogEntry, ScanMessage};
use zeststepper_engine::plugins::{PluginNotice, PluginStatus, apply_notice, plugin_mut};
use zeststepper_engine::{Controller, Engine, PlayMode, PluginOwner, SampleBank, render};
use zeststepper_model::automation::{Curve, Point};
use zeststepper_model::{Device, Note, ParamOwner, ParamTarget, PluginRef, Project, SlotId};

const HOST: &str = env!("CARGO_BIN_EXE_zeststepper-plugin-host");
const RATE: f32 = 48_000.0;

fn library() -> PathBuf {
    let name = "libtest_gain.so";
    let near = std::env::current_exe().unwrap();
    let mut folders: Vec<PathBuf> = near.ancestors().take(6).map(|p| p.join("examples")).collect();
    folders.push(Path::new(HOST).parent().unwrap().join("examples"));
    folders.into_iter().map(|f| f.join(name)).find(|p| p.is_file()).expect("the example library test_gain is built")
}

fn scan() -> Vec<CatalogEntry> {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(std::thread::current().name().unwrap_or("scan"));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::copy(library(), folder.join("test_gain.so")).unwrap();
    let none = serde_json::json!({ "standard": false, "extra": [] });
    let own = serde_json::json!({ "standard": false, "extra": [folder] });
    let config = serde_json::json!({ "ladspa": own, "lv2": none, "clap": none, "vst3": none, "vst2": none });
    let scan = zest_host_ipc::scan(Path::new(HOST), &config, || {}).unwrap();
    loop {
        match scan.messages.recv_timeout(Duration::from_secs(20)).expect("the scan finishes") {
            ScanMessage::Progress { .. } => {}
            ScanMessage::Complete { plugins } => return plugins,
        }
    }
}

fn reference(entry: &CatalogEntry) -> PluginRef {
    PluginRef {
        format: entry.key.format.clone(),
        uri: entry.key.uri.clone(),
        name: entry.name.clone(),
        info: entry.info.clone().into(),
        ..PluginRef::default()
    }
}

struct Studio {
    project: Arc<Project>,
    controller: Controller,
    engine: Engine,
    slot: SlotId,
    problems: Vec<String>,
}

impl Studio {
    fn new() -> Self {
        let entry = scan().into_iter().find(|p| p.name == "Test Gain").expect("the test plugin is found");
        assert_eq!((entry.audio_inputs, entry.audio_outputs), (2, 2));
        let mut project = Project::starter();
        let (pattern, kick) = (project.patterns[0].id, project.channels[0].id);
        for step in (0..16).step_by(2) {
            project.toggle_step(pattern, kick, step, true);
        }
        let track = project.channels[0].track;
        let slot = project.add_effect(track, Device::Plugin(reference(&entry))).unwrap();
        let (controller, engine) = Controller::new(RATE, Some(HOST.into()), Arc::new(|| {}), false);
        let mut studio = Self { project: Arc::new(project), controller, engine, slot, problems: Vec::new() };
        studio.sync();
        studio.wait_until(|s| s.controller.plugins.get(s.owner()).is_some_and(|p| p.status == PluginStatus::Ready));
        studio
    }

    fn owner(&self) -> PluginOwner {
        PluginOwner::Slot(self.slot)
    }

    fn sync(&mut self) {
        let mode = PlayMode::Pattern(self.project.patterns[0].id);
        self.controller.sync(&self.project, mode, &SampleBank::new());
    }

    fn poll(&mut self) {
        let notices = self.controller.poll().plugins;
        for notice in &notices {
            if let PluginNotice::Failed { message, .. } = notice {
                self.problems.push(message.clone());
            }
            apply_notice(Arc::make_mut(&mut self.project), notice);
        }
        if !notices.is_empty() {
            self.sync();
        }
    }

    fn wait_until(&mut self, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(Instant::now() < end, "waited too long: {:?}", self.problems);
            self.poll();
            self.play(0.005);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn play(&mut self, seconds: f32) -> f32 {
        let mut peak = 0.0f32;
        for _ in 0..(seconds * RATE / 256.0).ceil() as usize {
            let (mut left, mut right) = ([0.0; 256], [0.0; 256]);
            self.engine.process(&mut left, &mut right, &[]);
            peak = left.iter().chain(&right).fold(peak, |a, x| a.max(x.abs()));
            std::thread::sleep(Duration::from_micros(300));
        }
        peak
    }

    fn set(&mut self, name: &str, value: f32) {
        let owner = self.owner();
        let index = self.controller.plugins.get(owner).unwrap().params.iter().find(|p| p.name == name).unwrap().index;
        let notice = PluginNotice::Parameter { owner, index, value };
        apply_notice(Arc::make_mut(&mut self.project), &notice);
        self.sync();
    }
}

#[test]
fn a_plugin_effect_changes_the_sound_and_survives_saving() {
    let mut studio = Studio::new();
    studio.controller.send(zeststepper_engine::engine::Message::Play(zeststepper_engine::Start::Now));
    let normal = studio.play(1.0);
    assert!(normal > 0.05, "peak {normal}");
    studio.set("Gain", 0.0);
    studio.play(0.5);
    assert!(studio.play(1.0) < 1e-4);
    studio.set("Gain", 2.0);
    studio.play(0.3);
    let loud = studio.play(1.0);
    assert!((loud / normal - 2.0).abs() < 0.2, "{loud} against {normal}");
    for notice in studio.controller.plugins.save_states(None, Duration::from_secs(5)) {
        apply_notice(Arc::make_mut(&mut studio.project), &notice);
    }
    let Device::Plugin(saved) = &studio.project.slot(studio.slot).unwrap().device else { panic!("a plugin") };
    assert!(saved.params.iter().any(|p| p.1 == 2.0), "{saved:?}");
    assert!(studio.problems.is_empty(), "{:?}", studio.problems);
}

#[test]
fn automation_reaches_a_plugin_at_its_exact_place() {
    let mut studio = Studio::new();
    let gain = studio.controller.plugins.get(studio.owner()).unwrap().params.iter().find(|p| p.name == "Gain").unwrap().index;
    let slot = studio.slot;
    let project = Arc::make_mut(&mut studio.project);
    let (pattern, track) = (project.patterns[0].id, project.channels[0].track);
    let sample = project.add_sample("flat".into());
    let mut samples = SampleBank::new();
    samples.insert(sample, Arc::new(zeststepper_dsp::Sample::mono(vec![0.25; 200_000], RATE)));
    let flat = project.add_channel("Flat", Device::sampler(sample));
    project.channel_mut(flat).unwrap().track = track;
    project.set_notes(pattern, project.channels[0].id, Vec::new());
    project.set_notes(pattern, flat, vec![Note::new(0, 3840, 60)]);
    let target = ParamTarget { owner: ParamOwner::Slot(slot), param: gain.to_string() };
    project.add_automation("Gain", target, 0.0, 3840);
    let mut moves = project.automations.pop().unwrap();
    let point = |tick, value, curve| Point { tick, value, curve };
    Arc::make_mut(&mut moves).points = vec![
        point(0, 0.0, Curve::Hold),
        point(101, 1.0, Curve::Hold),
        point(1920, 1.0, Curve::Linear),
        point(2880, 3.0, Curve::Hold),
    ];
    project.pattern_mut(pattern).unwrap().moves.push(moves);
    let mode = PlayMode::Pattern(pattern);
    let settings = render::Settings { rate: RATE, mode, start: 0.0, longest_tail: 0.0, stems: Vec::new() };
    let mut out = Vec::new();
    render::render(&studio.project, &samples, &settings, Some(HOST.into()), &mut |_| true, &mut |o| {
        out.extend_from_slice(o.left);
        Ok(())
    })
    .unwrap();
    let start = out.iter().position(|x| x.abs() > 0.01).unwrap();
    assert_eq!(start, 101 * 25);
    let level = out[40_000];
    let far = (0..24_000).map(|i| (out[48_000 + i] / level - 1.0 - i as f32 / 12_000.0).abs()).fold(0.0, f32::max);
    assert!(far < 0.006, "a ramp in steps of 64 frames: {far}");
}

#[test]
fn a_tempo_knob_can_follow_the_song() {
    let mut studio = Studio::new();
    let tempo = |s: &Studio| {
        let plugin = s.controller.plugins.get(s.owner()).unwrap();
        plugin.value(plugin.tempo_knob().unwrap().index).unwrap()
    };
    studio.play(0.3);
    assert_ne!(tempo(&studio), 97.0);
    let keep = |studio: &mut Studio, on: bool| {
        let owner = studio.owner();
        plugin_mut(Arc::make_mut(&mut studio.project), owner).unwrap().keeps_time = Some(on);
        studio.sync();
    };
    Arc::make_mut(&mut studio.project).bpm = 97.0;
    keep(&mut studio, true);
    studio.wait_until(|s| tempo(s) == 97.0);
    Arc::make_mut(&mut studio.project).bpm = 300.0;
    studio.sync();
    studio.wait_until(|s| tempo(s) == 240.0);
    keep(&mut studio, false);
    studio.set("Tempo", 60.0);
    studio.wait_until(|s| tempo(s) == 60.0);
    studio.play(0.5);
    studio.poll();
    assert_eq!(tempo(&studio), 60.0);
    assert!(studio.problems.is_empty(), "{:?}", studio.problems);
}

#[test]
fn an_export_waits_for_the_plugin() {
    let mut studio = Studio::new();
    let mode = PlayMode::Pattern(studio.project.patterns[0].id);
    let peak = |studio: &Studio| {
        let settings = render::Settings { rate: RATE, mode, start: 0.0, longest_tail: 1.0, stems: Vec::new() };
        let mut peak = 0.0f32;
        let write = &mut |output: render::Output| {
            peak = output.left.iter().fold(peak, |a, x| a.max(x.abs()));
            Ok(())
        };
        render::render(&studio.project, &SampleBank::new(), &settings, Some(HOST.into()), &mut |_| true, write).unwrap();
        peak
    };
    let normal = peak(&studio);
    studio.set("Gain", 0.5);
    let quiet = peak(&studio);
    assert!(normal > 0.05 && (quiet / normal - 0.5).abs() < 0.02, "{quiet} against {normal}");
}

#[test]
fn a_crashing_plugin_does_not_stop_the_sound() {
    let mut studio = Studio::new();
    studio.controller.send(zeststepper_engine::engine::Message::Play(zeststepper_engine::Start::Now));
    assert!(studio.play(0.5) > 0.05);
    studio.set("Crash", 1.0);
    studio.wait_until(|s| !s.problems.is_empty());
    studio.play(0.2);
    assert!(studio.play(1.0) > 0.05, "the sound goes on without the plugin");
    let owner = studio.owner();
    studio.set("Crash", 0.0);
    studio.controller.plugins.restart(owner);
    studio.sync();
    studio.wait_until(|s| s.controller.plugins.get(s.owner()).is_some_and(|p| p.status == PluginStatus::Ready));
    studio.set("Gain", 0.0);
    studio.play(0.5);
    assert!(studio.play(1.0) < 1e-4, "the plugin works again");
}

#[test]
fn a_chosen_preset_starts_the_plugin_with_its_values_and_can_be_undone() {
    let mut studio = Studio::new();
    studio.controller.send(zeststepper_engine::engine::Message::Play(zeststepper_engine::Start::Now));
    let normal = studio.play(1.0);
    let before = studio.project.clone();
    let owner = studio.owner();
    let gain = studio.controller.plugins.get(owner).unwrap().params.iter().find(|p| p.name == "Gain").unwrap().index;
    let project = Arc::make_mut(&mut studio.project);
    let Device::Plugin(plugin) = &mut project.slot_mut(studio.slot).unwrap().device else { panic!("a plugin") };
    plugin.params = vec![(gain, 0.0)];
    plugin.turn += 1;
    studio.sync();
    assert_eq!(studio.controller.plugins.get(owner).unwrap().status, PluginStatus::Loading);
    studio.wait_until(|s| s.controller.plugins.get(s.owner()).is_some_and(|p| p.status == PluginStatus::Ready));
    studio.play(0.3);
    assert!(studio.play(1.0) < 1e-4, "the preset is silent");
    studio.project = before;
    studio.sync();
    studio.wait_until(|s| s.controller.plugins.get(s.owner()).is_some_and(|p| p.status == PluginStatus::Ready));
    studio.play(0.3);
    let again = studio.play(1.0);
    assert!((again / normal - 1.0).abs() < 0.1, "{again} against {normal}");
    assert!(studio.problems.is_empty(), "{:?}", studio.problems);
}
