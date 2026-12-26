use std::io::Write as _;
use std::path::PathBuf;

use super::*;
use crate::automation::{Curve, ParamOwner, ParamTarget};
use crate::project::*;
use crate::sound::Sound;
use crate::time::{Meter, MeterChange};

fn place(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("zeststepper-{}-{name}.dawproject", std::process::id()))
}

fn song() -> Project {
    let mut p = Project::empty();
    (p.bpm, p.meter) = (93.0, Meter::new(3, 4));
    let (bass, room) = (p.add_track("Bass & <Low>"), p.add_track("Room"));
    p.add_effect(bass, Device::BuiltIn { kind: "delay".into(), params: Params::from([("time".into(), 0.3)]), sample: None });
    let plugin = PluginRef {
        format: "VST3".into(),
        uri: "D39D5B69D6AF42FA1234567868495645".into(),
        name: "Room".into(),
        state: Some("AwAAAAECAwkI".into()),
        ..PluginRef::default()
    };
    let slot = p.add_effect(room, Device::Plugin(plugin)).unwrap();
    p.slot_mut(slot).unwrap().enabled = false;
    assert!(p.set_send(bass, room, Some(0.5)));
    p.track_mut(bass).unwrap().sends[1].before = true;
    (p.track_mut(bass).unwrap().volume, p.track_mut(bass).unwrap().pan) = (0.8, -0.5);
    let kick = p.add_sample("/sounds/kick 1.wav".into());
    let (lead, drum) = (p.add_channel("Lead", Device::built_in("synth")), p.add_channel("Kick", Device::sampler(kick)));
    p.channel_mut(lead).unwrap().track = bass;
    (p.channel_mut(drum).unwrap().track, p.channel_mut(drum).unwrap().mute) = (room, true);
    let pattern = p.patterns[0].id;
    p.pattern_mut(pattern).unwrap().steps = 12;
    let bent = Note { fine: 25.0, pan: 0.5, velocity: 0.5, ..Note::new(0, 1920, 48) };
    let slide = Note { slide: true, ..Note::new(960, 480, 55) };
    p.set_notes(pattern, lead, vec![bent, slide]);
    p.set_notes(pattern, drum, vec![Note::step(0), Note::step(4)]);
    let (one, two) = (p.lanes[0].id, p.lanes[1].id);
    p.add_clip(one, 0, 2880, ClipSource::Pattern(pattern));
    let later = p.add_clip(one, 2880, 5760, ClipSource::Pattern(pattern));
    p.clip_mut(later).unwrap().offset = 480;
    let sound = Sound { beats: 4, fade_in: 120, pitch: -2.0, ..Sound::default() };
    p.add_clip(two, 960, 1920, ClipSource::Audio { sample: kick, track: bass, gain: 0.5, sound });
    let volume = ParamTarget { owner: ParamOwner::Track(bass), param: "volume".into() };
    let moves = p.add_automation("Fade", volume, 0.5, 1920);
    p.add_clip(two, 3840, 1920, ClipSource::Automation(moves));
    let tempo = ParamTarget { owner: ParamOwner::Project, param: "tempo".into() };
    let tempo = p.add_automation("Tempo", tempo, 140.0, 960);
    p.add_clip(two, 5760, 960, ClipSource::Automation(tempo));
    p.markers.push(Marker { tick: 2880, name: "Verse".into() });
    p.meters.push(MeterChange { tick: 5760, meter: Meter::new(4, 4) });
    p
}

fn sound(_: SampleId) -> Option<SoundFile> {
    Some(SoundFile { data: vec![1, 2, 3], seconds: 2.0, rate: 48_000, channels: 1 })
}

#[test]
fn a_song_survives_the_trip() {
    let (song, path) = (song(), place("trip"));
    let left_out = write(&song, &path, sound).unwrap();
    assert!(left_out.is_empty(), "{left_out:?}");
    if let Some(folder) = std::env::var_os("ZESTSTEPPER_KEEP") {
        std::fs::copy(&path, PathBuf::from(folder).join("trip.dawproject")).unwrap();
    }
    let Imported { project, samples, left_out } = read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(left_out.is_empty(), "{left_out:?}");
    assert_eq!((project.bpm, project.meter, &project.markers, &project.meters), (93.0, song.meter, &song.markers, &song.meters));
    let track = |name: &str| project.tracks.iter().find(|t| t.name == name).unwrap();
    let (bass, room) = (track("Bass & <Low>"), track("Room"));
    assert_eq!(project.tracks.len(), 3);
    assert!((bass.volume - 0.8).abs() < 1e-3 && (bass.pan + 0.5).abs() < 1e-3);
    assert_eq!(bass.slots[0].device, song.tracks[1].slots[0].device);
    assert_eq!((bass.sends[0].to, bass.sends[1].to, bass.sends[1].before), (project.master().id, room.id, true));
    assert!((bass.sends[1].level - 0.5).abs() < 1e-3);
    let Device::Plugin(plugin) = &room.slots[0].device else { panic!() };
    assert_eq!((plugin.format.as_str(), plugin.uri.len(), plugin.state.as_deref()), ("VST3", 32, Some("AwAAAAECAwkI")));
    assert!(!room.slots[0].enabled);
    let channel = |name: &str| project.channels.iter().find(|c| c.name == name).unwrap();
    let (lead, drum) = (channel("Lead"), channel("Kick"));
    assert_eq!((lead.track, drum.track, drum.mute), (bass.id, room.id, true));
    let Device::BuiltIn { sample: Some(kick), .. } = &drum.device else { panic!() };
    assert_eq!(samples.get(kick), Some(&vec![1, 2, 3]));
    assert_eq!(project.samples[0].name, "kick 1");
    let of_lead: Vec<&Clip> = project.clips.iter().filter(|c| match c.source {
        ClipSource::Pattern(id) => !project.pattern(id).unwrap().notes_of(lead.id).is_empty(),
        _ => false,
    }).collect();
    assert_eq!(of_lead.iter().map(|c| (c.start, c.length, c.offset)).collect::<Vec<_>>(), [(0, 2880, 0), (2880, 5760, 480)]);
    assert_eq!(of_lead[0].source, of_lead[1].source);
    let ClipSource::Pattern(pattern) = of_lead[0].source else { panic!() };
    assert_eq!(project.pattern(pattern).unwrap().notes_of(lead.id), song.patterns[0].notes_of(song.channels[0].id));
    let audio = project.clips.iter().find(|c| matches!(c.source, ClipSource::Audio { .. })).unwrap();
    let ClipSource::Audio { sample, track, gain, sound } = audio.source else { panic!() };
    assert_eq!((sample, track, gain, audio.start, audio.length), (*kick, bass.id, 0.5, 960, 1920));
    assert_eq!((sound.beats, sound.fade_in, sound.pitch, sound.keep_pitch), (4, 120, -2.0, true));
    let moved = |owner: ParamOwner| {
        let automation = project.automations.iter().find(|a| a.target.owner == owner).unwrap();
        let clip = project.clips.iter().find(|c| c.source == ClipSource::Automation(automation.id)).unwrap();
        (clip.start, clip.length, automation.value_at(100.0))
    };
    assert_eq!(moved(ParamOwner::Project), (5760, 960, 140.0));
    let (start, length, value) = moved(ParamOwner::Track(bass.id));
    assert!((start, length) == (3840, 1920) && (value - 0.5).abs() < 1e-3);
}

fn foreign(name: &str, body: &str, files: &[(&str, &[u8])]) -> Imported {
    let path = place(name);
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file(PROJECT, options).unwrap();
    zip.write_all(body.as_bytes()).unwrap();
    for (name, data) in files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
    let read = read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    read
}

#[test]
fn a_file_from_another_program_is_read() {
    let body = r##"<?xml version="1.0" encoding="UTF-8"?>
<Project version="1.0"><Application name="Other" version="5"/>
<Transport><Tempo unit="bpm" value="120" id="tempo"/></Transport>
<Structure>
 <Track contentType="notes" id="k" name="Keys" color="#a2eabfff"><Channel role="regular" destination="main" id="kc">
  <Devices><ClapPlugin deviceID="org.keys" deviceName="Keys" deviceRole="instrument" id="d"><State path="plugins/k.clap-preset"/></ClapPlugin>
  <Compressor deviceName="Comp" deviceRole="audioFX"/></Devices>
  <Volume unit="decibel" value="-6" id="kv"/></Channel></Track>
 <Track contentType="tracks" id="g" name="Group"><Channel role="regular" id="gc" destination="main"/>
  <Track contentType="audio" id="l" name="Loop"><Channel role="regular" id="lc" destination="gc"/></Track></Track>
 <Track contentType="audio notes" id="m" name="Master"><Channel role="master" id="main"/></Track>
</Structure>
<Arrangement><Lanes timeUnit="beats">
 <Lanes track="k"><Clips>
  <Clip time="4" duration="6" playStart="1" loopStart="1" loopEnd="3" name="Riff"><Notes><Note time="0" duration="1" channel="0" key="60"/><Note time="1" duration="4" channel="0" key="62" vel="1"/></Notes></Clip>
  <Clip time="100" duration="200"><Notes><Note time="0" duration="1" channel="0" key="60"/><Note time="150" duration="1" channel="0" key="64"/></Notes></Clip>
 </Clips></Lanes>
 <Lanes track="l"><Clips><Clip time="0" duration="8" playStart="0">
   <Clips><Clip time="0" duration="16" playStart="0" contentTimeUnit="beats" fadeInTime="0.5" fadeTimeUnit="beats">
    <Warps timeUnit="beats" contentTimeUnit="seconds"><Audio algorithm="stretch" channels="2" duration="4" sampleRate="44100"><File path="audio/loop.wav"/></Audio>
    <Warp time="0" contentTime="0"/><Warp time="16" contentTime="4"/></Warps></Clip></Clips>
  </Clip><Clip time="8" duration="2" contentTimeUnit="seconds" playStart="1"><Audio channels="2" duration="4" sampleRate="44100"><File path="audio/loop.wav"/></Audio></Clip></Clips></Lanes>
 <Points unit="linear"><Target parameter="kv"/><RealPoint time="0" value="1"/><RealPoint time="4" value="0.25" interpolation="linear"/></Points>
 <Points unit="linear"><Target parameter="unknown"/><RealPoint time="0" value="1"/></Points>
</Lanes></Arrangement></Project>"##;
    let Imported { project, samples, left_out } = foreign("other", body, &[("audio/loop.wav", b"loop"), ("plugins/k.clap-preset", b"abc")]);
    let names: Vec<&str> = project.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names[1..], ["Group", "Keys"]);
    let keys = &project.tracks[2];
    assert!((keys.volume.powi(2) - 0.501).abs() < 0.01 && keys.color == 0xa2eabf && keys.slots.len() == 1);
    let Device::Plugin(plugin) = &project.channels[0].device else { panic!() };
    assert_eq!((plugin.uri.as_str(), plugin.state.as_deref()), ("org.keys", Some("YWJj")));
    let audio: Vec<(&Clip, Sound)> = project.clips.iter().filter_map(|c| match c.source {
        ClipSource::Audio { sound, track, .. } => {
            assert_eq!(track, project.tracks[1].id);
            Some((c, sound))
        }
        _ => None,
    }).collect();
    assert_eq!((audio[0].0.start, audio[0].0.length, audio[0].1.beats, audio[0].1.fade_in), (0, 7680, 16, 480));
    assert_eq!((audio[1].0.start, audio[1].0.offset, audio[1].1.speed, audio[1].1.beats), (7680, 1920, 1.0, 0));
    assert_eq!(samples.len(), 1);
    let mut notes: Vec<(u32, u8, u32)> = Vec::new();
    for clip in &project.clips {
        if let ClipSource::Pattern(id) = clip.source {
            let pattern = project.pattern(id).unwrap();
            notes.extend(pattern.notes_of(project.channels[0].id).iter().map(|n| ((clip.start + n.start) / 960, n.key, n.length / 960)));
        }
    }
    notes.sort();
    assert_eq!(notes, [(4, 62, 2), (6, 62, 2), (8, 62, 2), (100, 60, 1), (250, 64, 1)]);
    assert_eq!(project.automations.len(), 1);
    assert_eq!(left_out, ["automation of plugins and of some other controls", "built-in devices of other programs"]);
}

#[test]
fn other_ways_to_write_a_project_are_read() {
    let body = r##"<?xml version="1.0" encoding="UTF-8"?>
<Project version="1.0"><Application name="Other" version="1"/>
<Transport><Tempo unit="bpm" value="150" id="t"/><TimeSignature numerator="3" denominator="4"/></Transport>
<Structure>
 <Track contentType="" id="m" name="Master"><Channel role="master" id="mc"><Volume unit="linear" value="1" id="mv"/></Channel></Track>
 <Track contentType="notes" id="n" name="Notes"><Channel role="regular" destination="mc" id="nc">
  <Pan unit="linear" min="-1" max="1" value="-0.5" id="np"/><Volume unit="decibel" value="-inf" id="nv"/></Channel></Track>
 <Track contentType="audio" id="a" name="Audio"><Channel role="regular" destination="mc" id="ac"><Volume unit="percent" value="25" id="av"/></Channel></Track>
 <Track contentType="notes" id="e" name="Empty"><Channel role="regular" destination="mc" id="ec"/></Track>
</Structure>
<Arrangement>
 <Lanes timeUnit="seconds">
  <Clips track="n"><Clip time="0" duration="1.6"><Notes id="riff" timeUnit="beats"><Note time="1" duration="1" channel="0" key="60"/></Notes></Clip>
   <Clip time="3.2" duration="1.6" reference="riff"/>
   <Clip time="8" duration="1"><Points unit="normalized"><Target expression="channelController" channel="0" controller="1"/><RealPoint time="0" value="1"/></Points></Clip></Clips>
  <Clips track="a"><Clip time="4" duration="2" contentTimeUnit="seconds" playStart="1" playStop="3" fadeTimeUnit="seconds" fadeInTime="-0.5" fadeOutTime="0.2">
   <Audio channels="2" duration="3" sampleRate="44100"><File path="../sounds/one.wav" external="true"/></Audio></Clip></Clips>
  <Notes track="n" timeUnit="beats"><Note time="40" duration="1" channel="0" key="72"/></Notes>
  <Points track="a" unit="percent" timeUnit="beats"><Target parameter="av"/><RealPoint time="0" value="100"/><RealPoint time="4" value="25" interpolation="linear"/><RealPoint time="8" value="100"/></Points>
 </Lanes>
 <TempoAutomation unit="bpm" timeUnit="beats"><Target/><RealPoint time="0" value="150"/><RealPoint time="8" value="100" interpolation="hold"/></TempoAutomation>
</Arrangement></Project>"##;
    let Imported { project, samples, left_out } = foreign("ways", body, &[]);
    assert_eq!((project.bpm, project.meter.beats), (150.0, 3));
    let names: Vec<&str> = project.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Notes", "Empty"]);
    let track = |name: &str| project.tracks.iter().find(|t| t.name == name).unwrap();
    assert_eq!((track("Notes").volume, track("Notes").pan, track("Audio").volume), (0.0, -0.5, 0.5));
    let mut notes: Vec<(u32, u8)> = Vec::new();
    for clip in &project.clips {
        if let ClipSource::Pattern(id) = clip.source {
            notes.extend(project.pattern(id).unwrap().notes_of(project.channels[0].id).iter().map(|n| ((clip.start + n.start) / 960, n.key)));
        }
    }
    notes.sort();
    assert_eq!(notes, [(1, 60), (9, 60), (40, 72)]);
    let audio = project.clips.iter().find(|c| matches!(c.source, ClipSource::Audio { .. })).unwrap();
    let ClipSource::Audio { sound, sample, .. } = audio.source else { panic!() };
    assert_eq!((audio.start, audio.length, audio.offset, sound.fade_in, sound.fade_out), (8400, 6000, 1200, 1200, 480));
    assert!(samples.is_empty() && project.sample(sample).unwrap().path.ends_with("../sounds/one.wav"));
    let curves = |owner: ParamOwner| project.automations.iter().find(|a| a.target.owner == owner).unwrap().points.iter().map(|p| (p.value, p.curve)).collect::<Vec<_>>();
    assert_eq!(curves(ParamOwner::Track(track("Audio").id)), [(1.0, Curve::Hold), (0.5, Curve::Linear), (1.0, Curve::Hold)]);
    assert_eq!(curves(ParamOwner::Project), [(150.0, Curve::Hold), (100.0, Curve::Hold)]);
    assert_eq!(left_out, ["automation inside clips"]);
}
