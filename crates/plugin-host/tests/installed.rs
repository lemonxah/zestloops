use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use zest_host_ipc::{CatalogEntry, ScanMessage};
use zeststepper_engine::plugins::PluginStatus;
use zeststepper_engine::{Controller, Engine, PlayMode, PluginOwner, SampleBank};
use zeststepper_model::{ChannelId, Device, PluginRef, Project};

const HOST: &str = env!("CARGO_BIN_EXE_zeststepper-plugin-host");

fn scan() -> Vec<CatalogEntry> {
    let standard = serde_json::json!({ "standard": true, "extra": [] });
    let config = serde_json::json!({ "ladspa": standard, "lv2": standard, "clap": standard, "vst3": standard, "vst2": standard });
    let scan = zest_host_ipc::scan(Path::new(HOST), &config, || {}).unwrap();
    loop {
        match scan.messages.recv_timeout(Duration::from_secs(120)).expect("the scan finishes") {
            ScanMessage::Progress { .. } => {}
            ScanMessage::Complete { plugins } => return zeststepper_link::without_duplicates(plugins),
        }
    }
}

fn plugin_ref(entry: &CatalogEntry) -> PluginRef {
    PluginRef {
        format: entry.key.format.clone(),
        uri: entry.key.uri.clone(),
        name: entry.name.clone(),
        info: entry.info.clone().into(),
        ..PluginRef::default()
    }
}

fn start(project: Project, channel: ChannelId) -> Result<(Controller, Engine), String> {
    let mode = PlayMode::Pattern(project.patterns[0].id);
    let project = Arc::new(project);
    let (mut controller, engine) = Controller::new(48_000.0, Some(HOST.into()), Arc::new(|| {}), false);
    controller.sync(&project, mode, &SampleBank::new());
    let start = Instant::now();
    loop {
        controller.poll();
        match controller.plugins.get(PluginOwner::Channel(channel)).map(|p| p.status.clone()) {
            Some(PluginStatus::Ready) => break,
            Some(PluginStatus::Failed(message)) => return Err(message),
            _ if start.elapsed() > Duration::from_secs(30) => return Err("no answer".into()),
            _ => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    controller.sync(&project, mode, &SampleBank::new());
    Ok((controller, engine))
}

fn play(entry: &CatalogEntry) -> Result<(f32, Duration), String> {
    let mut project = Project::empty();
    let channel = project.add_channel(&entry.name, Device::Plugin(plugin_ref(entry)));
    let began = Instant::now();
    let (mut controller, mut engine) = start(project, channel)?;
    let loaded = began.elapsed();
    let mut peak = 0.0f32;
    for block in 0..700 {
        if block == 100 {
            [36, 48, 60, 64].iter().for_each(|key| controller.note_on(channel, *key, 0.9));
        }
        let (mut left, mut right) = ([0.0; 256], [0.0; 256]);
        engine.process(&mut left, &mut right, &[]);
        peak = left.iter().chain(&right).fold(peak, |a, x| a.max(x.abs()));
        std::thread::sleep(Duration::from_millis(3));
    }
    Ok((peak, loaded))
}

#[test]
#[ignore = "uses the plugins that are installed on this computer"]
fn installed_zestkeys_instruments_make_sound() {
    let found = scan();
    println!("{} plugins", found.len());
    let keys: Vec<_> = found.iter().filter(|e| zeststepper_link::is_zestkeys(e)).collect();
    assert!(!keys.is_empty(), "ZestKeys is not installed");
    let mut quiet = Vec::new();
    for entry in keys {
        let result = play(entry);
        println!("{} ({}): {result:?}", entry.name, entry.key.format);
        if !matches!(result, Ok((peak, _)) if peak > 0.001 && peak.is_finite()) {
            quiet.push(entry.name.clone());
        }
    }
    assert!(quiet.is_empty(), "no sound from {quiet:?}");
}

fn sung(entry: &CatalogEntry, fine: f32, pan: f32, slide: Option<u8>) -> Option<(Vec<f32>, f32)> {
    use zeststepper_model::Note;
    let mut project = Project::empty();
    let plugin = PluginRef {
        format: entry.key.format.clone(),
        uri: entry.key.uri.clone(),
        name: entry.name.clone(),
        info: entry.info.clone().into(),
        ..PluginRef::default()
    };
    let channel = project.add_channel(&entry.name, Device::Plugin(plugin));
    let pattern = project.patterns[0].id;
    let mut notes = vec![Note { fine, pan, ..Note::new(0, 3600, 57) }];
    notes.extend(slide.map(|key| Note { slide: true, ..Note::new(1440, 240, key) }));
    project.set_notes(pattern, channel, notes);
    let settings = zeststepper_engine::render::Settings {
        rate: 48_000.0,
        mode: PlayMode::Pattern(pattern),
        start: 0.0,
        longest_tail: 0.5,
        stems: Vec::new(),
    };
    let (mut left, mut right) = (Vec::new(), Vec::new());
    zeststepper_engine::render::render(&Arc::new(project), &SampleBank::new(), &settings, Some(HOST.into()), &mut |_| true, &mut |out| {
        left.extend_from_slice(out.left);
        right.extend_from_slice(out.right);
        Ok(())
    })
    .ok()?;
    let loud = |side: &[f32]| side.iter().map(|x| x * x).sum::<f32>().sqrt();
    let balance = loud(&right) / loud(&left).max(1e-9);
    left.iter_mut().zip(&right).for_each(|(l, r)| *l += r);
    let sound = zeststepper_dsp::Sample::mono(left, 48_000.0);
    let tune = zeststepper_dsp::voice::Tune::find(&sound);
    Some((tune.notes.iter().map(|n| n.key).collect(), balance))
}

#[test]
#[ignore = "uses the plugins that are installed on this computer"]
fn installed_synths_follow_the_pitch_and_pan_of_a_note() {
    let found = scan();
    let known = ["Surge XT", "Vital", "Odin2"];
    let mut follows = Vec::new();
    let mut silent = Vec::new();
    for entry in found.iter().filter(|e| known.contains(&e.name.as_str()) || zeststepper_link::is_zestkeys(e)) {
        let (Some(plain), Some(fine), Some(slid)) = (sung(entry, 0.0, 0.0, None), sung(entry, 40.0, 0.8, None), sung(entry, 0.0, 0.0, Some(64))) else { continue };
        if plain.1 == 0.0 {
            silent.push(entry.name.clone());
        }
        println!("{} ({}): {:?} {:?} {:?}", entry.name, entry.key.format, plain, fine, slid);
        let (Some(a), Some(b), Some(c)) = (plain.0.first(), fine.0.first(), slid.0.last()) else { continue };
        if (b - a - 0.4).abs() < 0.1 && (c - a - 7.0).abs() < 0.3 && fine.1 > plain.1 * 1.3 {
            follows.push(format!("{} ({})", entry.name, entry.key.format));
        }
    }
    println!("follow the pitch, slide and pan of a note: {follows:?}");
    println!("silent: {silent:?}");
    let quiet = silent.iter().filter(|name| name.starts_with("ZestKeys")).count();
    assert_eq!(quiet, 0);
    let has_surge = found.iter().any(|e| e.name == "Surge XT" && e.key.format == "CLAP");
    assert!(!follows.is_empty() || !has_surge);
}

#[test]
#[ignore = "uses the plugins that are installed on this computer"]
fn an_installed_instrument_plays_inside_a_patch() {
    use zeststepper_model::Note;
    use zeststepper_model::patch::{PATCH_IN, PATCH_OUT, Patch, Wire};
    let found = scan();
    let entry = found.iter().find(|e| zeststepper_link::is_zestkeys(e) && e.key.format == "CLAP").or_else(|| found.iter().find(|e| e.name == "Surge XT"));
    let entry = entry.expect("an instrument is installed");
    let plugin = Device::Plugin(PluginRef {
        format: entry.key.format.clone(),
        uri: entry.key.uri.clone(),
        name: entry.name.clone(),
        info: entry.info.clone().into(),
        ..PluginRef::default()
    });
    let render = |device: Device| {
        let mut project = Project::empty();
        let channel = project.add_channel("Test", device);
        let pattern = project.patterns[0].id;
        project.set_notes(pattern, channel, vec![Note::new(0, 1920, 60)]);
        let settings = zeststepper_engine::render::Settings {
            rate: 48_000.0,
            mode: PlayMode::Pattern(pattern),
            start: 0.0,
            longest_tail: 0.5,
            stems: Vec::new(),
        };
        let mut peak = 0.0f32;
        zeststepper_engine::render::render(&Arc::new(project), &SampleBank::new(), &settings, Some(HOST.into()), &mut |_| true, &mut |out| {
            peak = out.left.iter().chain(out.right).fold(peak, |a, x| a.max(x.abs()));
            Ok(())
        })
        .unwrap();
        peak
    };
    let patch = |level: f32| {
        let mut patch = Patch::instrument();
        let part = patch.add(plugin.clone(), true, (0.0, 0.0)).unwrap();
        patch.part_mut(part).unwrap().mix.level = level;
        for (from, to) in [(PATCH_IN, part), (part, PATCH_OUT)] {
            patch.connect(Wire { from, to, key: false });
        }
        Device::Patch(patch)
    };
    let (alone, inside, quiet) = (render(plugin.clone()), render(patch(1.0)), render(patch(0.5)));
    println!("{} ({}): alone {alone}, in a patch {inside}, at half the level {quiet}", entry.name, entry.key.format);
    assert!(alone > 0.001 && (inside / alone - 1.0).abs() < 0.1, "{alone} and {inside}");
    assert!((quiet / inside - 0.25).abs() < 0.05, "{quiet} and {inside}");
}

#[test]
#[ignore = "uses the plugins that are installed on this computer"]
fn every_output_reaches_its_own_track() {
    let entries = scan();
    let Some(entry) = entries.iter().find(|e| e.is_instrument() && e.name.ends_with("Drumkit Multi")) else { return };
    let mut project = Project::empty();
    let channel = project.add_channel(&entry.name, Device::Plugin(plugin_ref(entry)));
    project.separate_outs(channel, entry.audio_outputs as u8);
    let tracks: Vec<_> = project.channel(channel).unwrap().outs.iter().map(|o| o.track).collect();
    assert_eq!(tracks.len(), entry.audio_outputs - 1);
    let (mut controller, mut engine) = start(project, channel).unwrap();
    let mut peaks = vec![0.0f32; tracks.len() + 1];
    for block in 0..1500 {
        if block % 100 == 50 {
            [36, 38, 42, 45, 47, 49, 51].iter().for_each(|key| controller.note_on(channel, *key, 0.9));
        }
        let (mut left, mut right) = ([0.0; 256], [0.0; 256]);
        engine.process(&mut left, &mut right, &[]);
        for (peak, track) in peaks[1..].iter_mut().zip(&tracks) {
            let [l, r] = engine.track_output(controller.track_index(*track).unwrap()).unwrap();
            assert_eq!(l, r);
            *peak = l.iter().fold(*peak, |a, x| a.max(x.abs()));
        }
        peaks[0] = left.iter().fold(peaks[0], |a, x| a.max(x.abs()));
        std::thread::sleep(Duration::from_millis(3));
    }
    println!("{}: {peaks:?}", entry.name);
    assert!(peaks.iter().filter(|p| **p > 0.01).count() > 3, "{peaks:?}");
}

#[test]
#[ignore = "uses the plugins that are installed on this computer"]
fn the_arpeggiator_of_zestkeys_follows_the_tempo_of_the_song() {
    let found = scan();
    let entry = found.iter().find(|e| e.name == "ZestKeys Synth" && e.key.format == "CLAP").expect("ZestKeys Synth is installed");
    let mut project = Project::empty();
    let channel = project.add_channel("Synth", Device::Plugin(plugin_ref(entry)));
    let params = {
        let (controller, _engine) = start(project, channel).unwrap();
        let plugin = controller.plugins.get(zeststepper_engine::PluginOwner::Channel(channel)).unwrap();
        println!("{:?}", plugin.led());
        let index = |name: &str| plugin.params.iter().find(|p| p.name == name).unwrap().index;
        [("Arpeggiator", 1.0), ("Decay", 0.12), ("Sustain", 0.0), ("Release", 0.0), ("Echo", 0.0), ("Chorus", 0.0)].map(|(n, v)| (index(n), v))
    };
    let hits = |bpm: f64, keeps_time: bool| {
        let plugin = PluginRef { params: params.to_vec(), keeps_time: Some(keeps_time), ..plugin_ref(entry) };
        let mut project = Project::empty();
        project.bpm = bpm;
        let channel = project.add_channel("Synth", Device::Plugin(plugin));
        let pattern = project.patterns[0].id;
        project.set_notes(pattern, channel, vec![zeststepper_model::Note::new(0, 3840, 60)]);
        let mode = PlayMode::Pattern(pattern);
        let settings = zeststepper_engine::render::Settings { rate: 48_000.0, mode, start: 0.0, longest_tail: 0.0, stems: Vec::new() };
        let mut sound = Vec::new();
        zeststepper_engine::render::render(&Arc::new(project), &SampleBank::new(), &settings, Some(HOST.into()), &mut |_| true, &mut |out| {
            sound.extend_from_slice(out.left);
            Ok(())
        })
        .unwrap();
        let levels: Vec<f32> = sound.chunks(480).map(|c| c.iter().fold(0.0f32, |a, x| a.max(x.abs()))).collect();
        let loudest = levels.iter().copied().fold(0.0, f32::max);
        assert!(loudest > 0.01, "the synth is heard");
        let (mut count, mut is_open) = (0, true);
        for level in levels {
            if is_open && level > loudest * 0.6 {
                count += 1;
                is_open = false;
            }
            is_open |= level < loudest * 0.3;
        }
        count
    };
    let found = [(60.0, true), (90.0, true), (60.0, false)].map(|(bpm, keeps)| hits(bpm, keeps));
    println!("{found:?} notes in a bar at 60 and 90, and at 60 with the tempo of the plugin");
    assert_eq!(found[0], found[1]);
    assert_ne!(found[0], found[2]);
}

#[test]
#[ignore = "uses the plugins that are installed on this computer"]
fn a_program_change_chooses_a_preset_of_zestkeys_and_is_saved() {
    use std::time::Instant;
    use zeststepper_engine::PluginOwner;
    use zeststepper_engine::plugins::{PluginNotice, PluginStatus, apply_notice};
    let found = scan();
    let entry = found.iter().find(|e| e.name == "ZestKeys Piano" && e.key.format == "CLAP").expect("ZestKeys Piano is installed");
    println!("{}", entry.key.uri);
    let mut project = Project::empty();
    let channel = project.add_channel("Piano", Device::Plugin(plugin_ref(entry)));
    let mode = PlayMode::Pattern(project.patterns[0].id);
    let owner = PluginOwner::Channel(channel);
    let mut project = Arc::new(project);
    let start = |project: &mut Arc<Project>, program: Option<u8>| -> Vec<(usize, f32)> {
        let (mut controller, mut engine) = zeststepper_engine::Controller::new(48_000.0, Some(HOST.into()), Arc::new(|| {}), false);
        controller.sync(project, mode, &SampleBank::new());
        let end = Instant::now() + Duration::from_secs(30);
        let mut run = |controller: &mut zeststepper_engine::Controller, project: &mut Arc<Project>, blocks: usize| {
            for _ in 0..blocks {
                let notices = controller.poll().plugins;
                for notice in &notices {
                    assert!(!matches!(notice, PluginNotice::Failed { .. }), "{notice:?}");
                    apply_notice(Arc::make_mut(project), notice);
                }
                if !notices.is_empty() {
                    controller.sync(project, mode, &SampleBank::new());
                }
                engine.process(&mut [0.0; 256], &mut [0.0; 256], &[]);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        while !controller.plugins.get(owner).is_some_and(|p| p.status == PluginStatus::Ready) {
            assert!(Instant::now() < end, "the plugin does not start");
            run(&mut controller, project, 1);
        }
        run(&mut controller, project, 40);
        if let Some(program) = program {
            controller.choose_program(channel, program);
            run(&mut controller, project, 100);
        }
        for notice in controller.plugins.save_states(None, Duration::from_secs(5)) {
            apply_notice(Arc::make_mut(project), &notice);
        }
        let Device::Plugin(plugin) = &project.channel(channel).unwrap().device else { panic!("a plugin") };
        plugin.params.clone()
    };
    let first = start(&mut project, None);
    let chosen = start(&mut project, Some(3));
    let differ = |a: &[(usize, f32)], b: &[(usize, f32)]| a.iter().filter(|p| b.iter().any(|q| q.0 == p.0 && (q.1 - p.1).abs() > 1e-4)).count();
    println!("{} of {} parameters differ", differ(&first, &chosen), first.len());
    assert!(differ(&first, &chosen) > 2);
    let opened = start(&mut project, None);
    assert_eq!(differ(&chosen, &opened), 0, "the project opens with the chosen preset");
}

#[test]
#[ignore = "uses the plugins that are installed on this computer"]
fn presets_of_zestkeys_are_listed_by_program() {
    let entries: Vec<_> = scan().into_iter().filter(|e| e.name.starts_with("ZestKeys") && e.key.format == "CLAP").collect();
    assert!(!entries.is_empty(), "ZestKeys is installed");
    for entry in entries {
        let mut project = Project::empty();
        let channel = project.add_channel(&entry.name, Device::Plugin(plugin_ref(&entry)));
        let (controller, _engine) = start(project, channel).unwrap();
        let programs = &controller.plugins.get(PluginOwner::Channel(channel)).unwrap().programs;
        println!("{}: {} names, {:?}", entry.name, programs.len(), programs.iter().take(3).collect::<Vec<_>>());
        assert!(programs.iter().enumerate().all(|(i, (program, name))| *program as usize == i && !name.is_empty()));
    }
}
