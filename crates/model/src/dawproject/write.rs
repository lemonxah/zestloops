use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::xml::Xml;
use super::{METADATA, OWN, OwnState, PROJECT, vst_preset};
use crate::automation::{Automation, Curve, ParamOwner, ParamTarget};
use crate::file::FileError;
use crate::project::*;
use crate::sound::Sound;
use crate::time::{TICKS_PER_QUARTER, Tick};

const CURVE_PARTS: i64 = 8;

type Moves = BTreeMap<String, (ParamTarget, Vec<(Tick, f32, bool)>)>;

pub struct SoundFile {
    pub data: Vec<u8>,
    pub seconds: f64,
    pub rate: u32,
    pub channels: u32,
}

struct Writer<'a> {
    project: &'a Project,
    xml: Xml,
    files: BTreeMap<String, Vec<u8>>,
    sounds: HashMap<SampleId, (String, f64, u32, u32)>,
    left_out: BTreeSet<&'static str>,
}

fn beats(ticks: Tick) -> f64 {
    ticks as f64 / TICKS_PER_QUARTER as f64
}

fn color(color: u32) -> String {
    format!("#{:06x}", color & 0xff_ffff)
}

fn safe(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || " .-_".contains(c) { c } else { '_' }).collect()
}

fn owner_id(owner: ParamOwner) -> Option<String> {
    Some(match owner {
        ParamOwner::Channel(id) => format!("device_n{}", id.0),
        ParamOwner::Slot(id) => format!("device_s{}", id.0),
        ParamOwner::ChannelMix(id) => format!("n{}", id.0),
        ParamOwner::Track(id) => format!("t{}", id.0),
        ParamOwner::Project => "project".into(),
        ParamOwner::Clip(_) | ParamOwner::Modulator(_) => return None,
    })
}

fn param_id(target: &ParamTarget) -> Option<String> {
    let name: String = target.param.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    Some(format!("{}_{name}", owner_id(target.owner)?))
}

fn outside(target: &ParamTarget, value: f32) -> Option<(f64, &'static str)> {
    let value = value as f64;
    match (target.owner, target.param.as_str()) {
        (ParamOwner::Project, "tempo") => Some((value, "bpm")),
        (ParamOwner::ChannelMix(_) | ParamOwner::Track(_), "volume") => Some((value * value, "linear")),
        (ParamOwner::ChannelMix(_) | ParamOwner::Track(_), "pan") => Some((value * 0.5 + 0.5, "normalized")),
        (ParamOwner::Channel(_) | ParamOwner::Slot(_), _) => Some((value, "linear")),
        _ => None,
    }
}

impl Writer<'_> {
    fn real(&mut self, element: &str, target: &ParamTarget, value: f32, range: (f64, f64)) {
        let (Some(id), Some((value, unit))) = (param_id(target), outside(target, value)) else { return };
        let name = target.param.as_str();
        let (min, max) = range;
        self.xml.empty(element, &[("max", &max), ("min", &min), ("unit", &unit), ("value", &value), ("id", &id), ("name", &name)]);
    }

    fn switch(&mut self, element: &str, on: bool, id: &str) {
        self.xml.empty(element, &[("value", &on), ("id", &id)]);
    }

    fn device(&mut self, device: &Device, owner: ParamOwner, enabled: bool) {
        let Some(id) = owner_id(owner) else { return };
        let role = if matches!(owner, ParamOwner::Channel(_)) { "instrument" } else { "audioFX" };
        let on = format!("{id}_on");
        match device {
            Device::BuiltIn { .. } | Device::Patch(_) => {
                let none = Params::new();
                let (kind, params) = match device {
                    Device::BuiltIn { kind, params, .. } => (kind.as_str(), params),
                    _ => ("patch", &none),
                };
                let name = format!("{OWN}{kind}");
                self.xml.open("BuiltinDevice", &[("deviceID", &name), ("deviceName", &kind), ("deviceRole", &role), ("loaded", &true), ("id", &id)]);
                let automated = self.project.automations.iter().filter(|a| a.target.owner == owner).map(|a| (a.target.param.clone(), 0.0));
                let mut all: BTreeMap<String, f32> = automated.collect();
                all.extend(params.iter().map(|(k, v)| (k.clone(), *v)));
                self.xml.open("Parameters", &[]);
                for (param, value) in all {
                    let target = ParamTarget { owner, param: param.clone() };
                    if let Some(id) = param_id(&target) {
                        self.xml.empty("RealParameter", &[("unit", &"linear"), ("value", &value), ("id", &id), ("name", &param)]);
                    }
                }
                self.xml.close("Parameters");
                self.switch("Enabled", enabled, &on);
                let sounds = device.samples().filter_map(|id| Some((id, self.sounds.get(&id)?.0.clone()))).collect();
                let state = OwnState { device: device.clone(), sounds };
                if let Ok(state) = serde_json::to_vec(&state) {
                    self.state(&format!("devices/{id}.json"), state);
                }
                self.xml.close("BuiltinDevice");
            }
            Device::Plugin(plugin) => {
                let (element, extension) = match plugin.format.as_str() {
                    "CLAP" => ("ClapPlugin", "clap-preset"),
                    "VST3" => ("Vst3Plugin", "vstpreset"),
                    "VST2" => ("Vst2Plugin", "fxp"),
                    _ => ("Device", "state"),
                };
                let class = plugin.uri.split('#').next().unwrap_or_default();
                self.xml.open(element, &[("deviceID", &class), ("deviceName", &plugin.name), ("deviceRole", &role), ("loaded", &true), ("id", &id), ("name", &plugin.name)]);
                self.xml.empty("Parameters", &[]);
                self.switch("Enabled", enabled, &on);
                let state = plugin.state.as_ref().and_then(|s| STANDARD.decode(s.as_bytes()).ok());
                let state = match plugin.format.as_str() {
                    "CLAP" => state,
                    "VST3" => state.and_then(|s| vst_preset::pack(class, &s)),
                    _ => {
                        self.left_out.insert("the settings of LV2, LADSPA and VST2 plugins");
                        None
                    }
                };
                if let Some(state) = state {
                    self.state(&format!("plugins/{id}.{extension}"), state);
                }
                self.xml.close(element);
            }
        }
    }

    fn state(&mut self, path: &str, data: Vec<u8>) {
        self.xml.empty("State", &[("path", &path)]);
        self.files.insert(path.into(), data);
    }

    fn mixer_track(&mut self, track: &MixerTrack) {
        let project = self.project;
        let is_master = track.id == project.master().id;
        let (id, channel) = (format!("t{}", track.id.0), format!("c{}", track.id.0));
        let content = if is_master { "audio notes" } else { "audio" };
        self.xml.open("Track", &[("contentType", &content), ("loaded", &true), ("id", &id), ("name", &track.name), ("color", &color(track.color))]);
        let main = track.sends.iter().position(|s| s.level == 1.0 && !s.before);
        let destination = main.map(|i| format!("c{}", track.sends[i].to.0));
        let role = if is_master { "master" } else { "effect" };
        let mut attributes: Vec<(&str, &dyn std::fmt::Display)> = vec![("audioChannels", &2), ("role", &role), ("solo", &track.solo), ("id", &channel)];
        if let Some(destination) = &destination {
            attributes.insert(1, ("destination", destination));
        }
        self.xml.open("Channel", &attributes);
        self.xml.open("Devices", &[]);
        for slot in &track.slots {
            self.device(&slot.device, ParamOwner::Slot(slot.id), slot.enabled);
            if slot.mix != 1.0 || slot.sidechain.is_some() {
                self.left_out.insert("the mix level and key input of effects");
            }
            if !slot.only_in.is_empty() {
                self.left_out.insert("that an effect works only in some patterns");
            }
        }
        self.xml.close("Devices");
        self.fader(ParamOwner::Track(track.id), track.mute, track.pan, track.volume, |new| {
            let others: Vec<(usize, &Send)> = track.sends.iter().enumerate().filter(|(i, _)| Some(*i) != main).collect();
            if others.is_empty() {
                return;
            }
            new.xml.open("Sends", &[]);
            for (number, send) in others {
                let to = format!("c{}", send.to.0);
                let id = format!("send_{}_{number}", track.id.0);
                new.xml.open("Send", &[("destination", &to), ("type", &if send.before { "pre" } else { "post" }), ("id", &id)]);
                let level = send.level as f64 * send.level as f64;
                new.xml.empty("Volume", &[("max", &2), ("min", &0), ("unit", &"linear"), ("value", &level), ("id", &format!("{id}_volume")), ("name", &"Send")]);
                new.xml.close("Send");
            }
            new.xml.close("Sends");
        });
        self.xml.close("Channel");
        self.xml.close("Track");
        if track.width != 1.0 || track.invert {
            self.left_out.insert("stereo width and polarity of mixer tracks");
        }
    }

    fn fader(&mut self, owner: ParamOwner, mute: bool, pan: f32, volume: f32, sends: impl FnOnce(&mut Self)) {
        let target = |param: &str| ParamTarget { owner, param: param.into() };
        let id = owner_id(owner).unwrap_or_default();
        self.switch("Mute", mute, &format!("{id}_mute"));
        self.real("Pan", &target("pan"), pan, (0.0, 1.0));
        sends(self);
        self.real("Volume", &target("volume"), volume, (0.0, 2.0));
    }

    fn channel(&mut self, channel: &Channel) {
        let id = format!("n{}", channel.id.0);
        self.xml.open("Track", &[("contentType", &"notes"), ("loaded", &true), ("id", &id), ("name", &channel.name), ("color", &color(channel.color))]);
        let destination = format!("c{}", channel.track.0);
        self.xml.open("Channel", &[("audioChannels", &2), ("destination", &destination), ("role", &"regular"), ("solo", &channel.solo), ("id", &format!("{id}_channel"))]);
        self.xml.open("Devices", &[]);
        self.device(&channel.device, ParamOwner::Channel(channel.id), true);
        self.xml.close("Devices");
        self.fader(ParamOwner::ChannelMix(channel.id), channel.mute, channel.pan, channel.volume, |_| {});
        self.xml.close("Channel");
        self.xml.close("Track");
        if channel.arp != Default::default() || channel.echo != Default::default() || !channel.also.is_empty() {
            self.left_out.insert("arpeggios, note echoes and layers");
        }
    }

    fn audio_track(&mut self, lane: &Lane, track: TrackId) {
        let id = format!("a{}_{}", lane.id.0, track.0);
        self.xml.open("Track", &[("contentType", &"audio"), ("loaded", &true), ("id", &id), ("name", &lane.name), ("color", &color(lane.color))]);
        let destination = format!("c{}", track.0);
        self.xml.open("Channel", &[("audioChannels", &2), ("destination", &destination), ("role", &"regular"), ("solo", &false), ("id", &format!("{id}_channel"))]);
        self.switch("Mute", !self.project.is_lane_heard(lane.id), &format!("{id}_mute"));
        self.xml.empty("Pan", &[("max", &1), ("min", &0), ("unit", &"normalized"), ("value", &0.5), ("id", &format!("{id}_pan"))]);
        self.xml.empty("Volume", &[("max", &2), ("min", &0), ("unit", &"linear"), ("value", &1), ("id", &format!("{id}_volume"))]);
        self.xml.close("Channel");
        self.xml.close("Track");
    }

    fn note(&mut self, note: &Note, slides: &[(Tick, Tick, f32)]) {
        let head: [(&str, &dyn std::fmt::Display); 6] = [
            ("time", &beats(note.start)),
            ("duration", &beats(note.length.max(1))),
            ("channel", &0),
            ("key", &note.key),
            ("vel", &note.velocity.clamp(0.0, 1.0)),
            ("rel", &((note.release + 1.0) / 2.0)),
        ];
        let tuned = note.fine != 0.0 || !slides.is_empty();
        if !tuned && note.pan == 0.0 {
            self.xml.empty("Note", &head);
            return;
        }
        self.xml.open("Note", &head);
        self.xml.open("Lanes", &[]);
        if tuned {
            let mut at = note.fine * 0.01;
            self.xml.open("Points", &[("unit", &"semitones")]);
            self.xml.empty("Target", &[("expression", &"transpose")]);
            let point = |new: &mut Self, tick: Tick, value: f32, kind: &str| {
                new.xml.empty("RealPoint", &[("time", &beats(tick)), ("value", &value), ("interpolation", &kind)]);
            };
            point(self, 0, at, "hold");
            for (from, to, value) in slides {
                point(self, from - note.start, at, "linear");
                at = *value;
                point(self, to - note.start, at, "hold");
            }
            self.xml.close("Points");
        }
        if note.pan != 0.0 {
            self.xml.open("Points", &[("unit", &"normalized")]);
            self.xml.empty("Target", &[("expression", &"pan")]);
            self.xml.empty("RealPoint", &[("time", &0), ("value", &(note.pan * 0.5 + 0.5)), ("interpolation", &"hold")]);
            self.xml.close("Points");
        }
        self.xml.close("Lanes");
        self.xml.close("Note");
    }

    fn notes(&mut self, notes: &[Note]) {
        let held: Vec<&Note> = notes.iter().filter(|n| !n.slide).collect();
        let mut slides: Vec<Vec<(Tick, Tick, f32)>> = vec![Vec::new(); held.len()];
        let mut moves: Vec<&Note> = notes.iter().filter(|n| n.slide).collect();
        moves.sort_by_key(|n| n.start);
        for slide in moves {
            let key = |i: usize| held[i].key as f32 + slides[i].last().map_or(held[i].fine * 0.01, |s| s.2);
            let sounding = (0..held.len()).filter(|i| held[*i].start <= slide.start && slide.start < held[*i].end());
            let nearest = sounding.min_by(|a, b| {
                let far = |i: usize| (key(i) - slide.key as f32).abs();
                far(*a).total_cmp(&far(*b))
            });
            if let Some(i) = nearest {
                slides[i].push((slide.start, slide.end(), slide.key as f32 + slide.fine * 0.01 - held[i].key as f32));
            }
        }
        if held.iter().any(|n| n.chance < 1.0) {
            self.left_out.insert("the chance of notes");
        }
        self.xml.open("Notes", &[]);
        held.iter().zip(&slides).for_each(|(note, slides)| self.note(note, slides));
        self.xml.close("Notes");
    }

    fn note_lanes(&mut self) {
        let project = self.project;
        for channel in &project.channels {
            let mut clips: Vec<(&Clip, &Pattern)> = Vec::new();
            for clip in project.clips.iter().filter(|c| project.is_lane_heard(c.lane)) {
                if let ClipSource::Pattern(id) = clip.source
                    && let Some(pattern) = project.pattern(id)
                    && !pattern.played(channel.id).is_empty()
                {
                    clips.push((clip, pattern));
                }
            }
            if clips.is_empty() {
                continue;
            }
            clips.sort_by_key(|c| c.0.start);
            self.xml.open("Lanes", &[("track", &format!("n{}", channel.id.0))]);
            let mut rest = clips;
            while !rest.is_empty() {
                let mut end = 0;
                let (now, later): (Vec<_>, Vec<_>) = rest.into_iter().partition(|(clip, _)| {
                    let fits = clip.start >= end;
                    end = if fits { clip.end() } else { end };
                    fits
                });
                self.xml.open("Clips", &[]);
                for (clip, pattern) in now {
                    let enable = !clip.mute;
                    let clip_color = color(pattern.color);
                    self.xml.open("Clip", &[("time", &beats(clip.start)), ("duration", &beats(clip.length)), ("playStart", &beats(clip.offset % pattern.length().max(1))), ("loopStart", &0), ("loopEnd", &beats(pattern.length())), ("enable", &enable), ("name", &pattern.name), ("color", &clip_color)]);
                    self.notes(&pattern.played(channel.id));
                    self.xml.close("Clip");
                }
                self.xml.close("Clips");
                rest = later;
            }
            self.xml.close("Lanes");
        }
        if project.patterns.iter().any(|p| !p.moves.is_empty()) {
            self.left_out.insert("automation inside patterns");
        }
        if project.swing > 0.0 {
            self.left_out.insert("swing");
        }
    }

    fn audio_clip(&mut self, clip: &Clip) {
        let ClipSource::Audio { sample, gain, sound, .. } = clip.source else { return };
        let Some((path, seconds, rate, channels)) = self.sounds.get(&sample).cloned() else { return };
        let bpm = self.project.bpm;
        let Sound { fade_in, fade_out, pitch, reverse, keep_pitch, .. } = sound;
        if reverse {
            self.left_out.insert("reversed playback of audio clips");
        }
        let playback = sound.playback(seconds, bpm);
        let whole = seconds / playback.time / 60.0 * bpm;
        let algorithm = if keep_pitch { "stretch" } else { "repitch" };
        let shown = self.project.samples.iter().find(|s| s.id == sample).map(|s| s.name.clone()).unwrap_or_default();
        self.xml.open("Clip", &[("time", &beats(clip.start)), ("duration", &beats(clip.length)), ("contentTimeUnit", &"beats"), ("playStart", &beats(clip.offset)), ("fadeTimeUnit", &"beats"), ("fadeInTime", &beats(fade_in)), ("fadeOutTime", &beats(fade_out)), ("enable", &!clip.mute), ("name", &shown)]);
        let moved = gain != 1.0 || pitch != 0.0;
        if moved {
            self.xml.open("Lanes", &[]);
        }
        self.xml.open("Warps", &[("contentTimeUnit", &"seconds"), ("timeUnit", &"beats")]);
        self.xml.open("Audio", &[("algorithm", &algorithm), ("channels", &channels), ("duration", &seconds), ("sampleRate", &rate)]);
        self.xml.empty("File", &[("path", &path)]);
        self.xml.close("Audio");
        self.xml.empty("Warp", &[("time", &0), ("contentTime", &0)]);
        self.xml.empty("Warp", &[("time", &whole), ("contentTime", &seconds)]);
        self.xml.close("Warps");
        if moved {
            for (expression, unit, value) in [("gain", "linear", gain as f64), ("transpose", "semitones", pitch as f64)] {
                self.xml.open("Points", &[("unit", &unit)]);
                self.xml.empty("Target", &[("expression", &expression)]);
                self.xml.empty("RealPoint", &[("time", &0), ("value", &value), ("interpolation", &"hold")]);
                self.xml.close("Points");
            }
            self.xml.close("Lanes");
        }
        self.xml.close("Clip");
    }

    fn audio_lanes(&mut self, places: &BTreeSet<(LaneId, TrackId)>) {
        let project = self.project;
        for (lane, track) in places {
            let here = |c: &&Clip| c.lane == *lane && matches!(c.source, ClipSource::Audio { track: t, .. } if t == *track);
            let mut clips: Vec<&Clip> = project.clips.iter().filter(here).collect();
            clips.sort_by_key(|c| c.start);
            self.xml.open("Lanes", &[("track", &format!("a{}_{}", lane.0, track.0))]);
            self.xml.open("Clips", &[]);
            clips.into_iter().for_each(|clip| self.audio_clip(clip));
            self.xml.close("Clips");
            self.xml.close("Lanes");
        }
    }

    fn moves(&mut self) -> Moves {
        let project = self.project;
        let mut found = Moves::new();
        let mut clips: Vec<&Clip> = project.clips.iter().filter(|c| !c.mute && project.is_lane_heard(c.lane)).collect();
        clips.sort_by_key(|c| c.start);
        for clip in clips {
            let ClipSource::Automation(id) = clip.source else { continue };
            let Some(automation) = project.automation(id) else { continue };
            let target = &automation.target;
            let is_plugin = match target.owner {
                ParamOwner::Channel(id) => project.channel(id).is_some_and(|c| matches!(c.device, Device::Plugin(_))),
                ParamOwner::Slot(id) => project.slot(id).is_some_and(|s| matches!(s.device, Device::Plugin(_))),
                _ => false,
            };
            let id = param_id(target).filter(|_| !is_plugin && outside(target, 0.0).is_some());
            let Some(id) = id else {
                self.left_out.insert("automation of plugins, sends and some other controls");
                continue;
            };
            let entry = found.entry(id).or_insert_with(|| (target.clone(), Vec::new()));
            entry.1.retain(|p| p.0 < clip.start);
            entry.1.extend(clip_points(clip, automation));
        }
        found
    }

    fn points(&mut self, element: &str, id: &str, target: &ParamTarget, points: &[(Tick, f32, bool)]) {
        let Some((_, unit)) = outside(target, 0.0) else { return };
        self.xml.open(element, &[("unit", &unit)]);
        self.xml.empty("Target", &[("parameter", &id)]);
        for (tick, value, hold) in points {
            let value = outside(target, *value).map_or(0.0, |v| v.0);
            self.xml.empty("RealPoint", &[("time", &beats(*tick)), ("value", &value), ("interpolation", &if *hold { "hold" } else { "linear" })]);
        }
        self.xml.close(element);
    }

    fn arrangement(&mut self, places: &BTreeSet<(LaneId, TrackId)>) {
        let project = self.project;
        let moves = self.moves();
        self.xml.open("Arrangement", &[("id", &"arrangement")]);
        self.xml.open("Lanes", &[("timeUnit", &"beats")]);
        self.note_lanes();
        self.audio_lanes(places);
        for (id, (target, points)) in moves.iter().filter(|m| m.1.0.owner != ParamOwner::Project) {
            let track = match target.owner {
                ParamOwner::Channel(id) | ParamOwner::ChannelMix(id) => format!("n{}", id.0),
                ParamOwner::Track(id) => format!("t{}", id.0),
                ParamOwner::Slot(slot) => match project.tracks.iter().find(|t| t.slots.iter().any(|s| s.id == slot)) {
                    Some(track) => format!("t{}", track.id.0),
                    None => continue,
                },
                _ => continue,
            };
            self.xml.open("Lanes", &[("track", &track)]);
            self.points("Points", id, target, points);
            self.xml.close("Lanes");
        }
        self.xml.close("Lanes");
        if !project.markers.is_empty() {
            self.xml.open("Markers", &[("timeUnit", &"beats")]);
            for marker in &project.markers {
                self.xml.empty("Marker", &[("time", &beats(marker.tick)), ("name", &marker.name)]);
            }
            self.xml.close("Markers");
        }
        if let Some((target, points)) = moves.get("project_tempo") {
            self.points("TempoAutomation", "project_tempo", target, points);
        }
        if !project.meters.is_empty() {
            self.xml.open("TimeSignatureAutomation", &[("timeUnit", &"beats")]);
            self.xml.empty("Target", &[("parameter", &"project_meter")]);
            let first = std::iter::once((0, project.meter));
            for (tick, meter) in first.chain(project.meters.iter().map(|m| (m.tick, m.meter))) {
                self.xml.empty("TimeSignaturePoint", &[("time", &beats(tick)), ("numerator", &meter.beats), ("denominator", &meter.unit)]);
            }
            self.xml.close("TimeSignatureAutomation");
        }
        self.xml.close("Arrangement");
    }

    fn project(&mut self) {
        let project = self.project;
        self.xml.open("Project", &[("version", &"1.0")]);
        self.xml.empty("Application", &[("name", &"ZestStepper"), ("version", &env!("CARGO_PKG_VERSION"))]);
        self.xml.open("Transport", &[]);
        let tempo = ParamTarget { owner: ParamOwner::Project, param: "tempo".into() };
        self.real("Tempo", &tempo, project.bpm as f32, (crate::time::MIN_BPM, crate::time::MAX_BPM));
        self.xml.empty("TimeSignature", &[("denominator", &project.meter.unit), ("numerator", &project.meter.beats), ("id", &"project_meter")]);
        self.xml.close("Transport");
        let places: BTreeSet<(LaneId, TrackId)> = project
            .clips
            .iter()
            .filter_map(|c| match c.source {
                ClipSource::Audio { track, .. } => Some((c.lane, track)),
                _ => None,
            })
            .collect();
        self.xml.open("Structure", &[]);
        project.channels.iter().for_each(|channel| self.channel(channel));
        for (lane, track) in &places {
            if let Some(lane) = project.lanes.iter().find(|l| l.id == *lane) {
                self.audio_track(lane, *track);
            }
        }
        project.tracks.iter().skip(1).chain(project.tracks.first()).for_each(|track| self.mixer_track(track));
        self.xml.close("Structure");
        self.arrangement(&places);
        self.xml.empty("Scenes", &[]);
        self.xml.close("Project");
    }
}

fn clip_points(clip: &Clip, automation: &Automation) -> Vec<(Tick, f32, bool)> {
    let (from, to) = (clip.offset, clip.offset + clip.length);
    let place = |tick: Tick| tick - from + clip.start;
    let mut out: Vec<(Tick, f32, bool)> = Vec::new();
    let mut last = Curve::Linear;
    for (index, point) in automation.points.iter().enumerate() {
        let next = automation.points.get(index + 1);
        if point.tick < from {
            last = point.curve;
        }
        if point.tick >= from && point.tick <= to {
            out.push((place(point.tick), point.value, point.curve == Curve::Hold));
        }
        if let (Curve::Bend(_), Some(next)) = (point.curve, next) {
            let span = next.tick as i64 - point.tick as i64;
            for part in 1..CURVE_PARTS {
                let tick = (point.tick as i64 + span * part / CURVE_PARTS) as Tick;
                if tick > point.tick.max(from) && tick < next.tick.min(to) {
                    out.push((place(tick), automation.value_at(tick as f64), false));
                }
            }
        }
    }
    if out.first().is_none_or(|p| p.0 > clip.start) {
        out.insert(0, (clip.start, automation.value_at(from as f64), last == Curve::Hold));
    }
    if out.last().is_none_or(|p| p.0 < clip.end()) {
        out.push((clip.end(), automation.value_at(to as f64), true));
    }
    out
}

pub fn write(project: &Project, path: &Path, sound: impl Fn(SampleId) -> Option<SoundFile>) -> Result<Vec<&'static str>, FileError> {
    let mut writer =
        Writer { project, xml: Xml::new(), files: BTreeMap::new(), sounds: HashMap::new(), left_out: BTreeSet::new() };
    let used = project.used_samples();
    for sample in project.samples.iter().filter(|s| used.contains(&s.id)) {
        let Some(file) = sound(sample.id) else { continue };
        let name = safe(&sample.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| sample.name.clone()));
        let name = format!("audio/{}-{name}", sample.id.0);
        writer.sounds.insert(sample.id, (name.clone(), file.seconds, file.rate, file.channels));
        writer.files.insert(name, file.data);
    }
    writer.project();
    let Writer { xml, files, left_out, .. } = writer;
    let mut about = Xml::new();
    about.open("MetaData", &[]);
    about.text("Title", &project.name);
    about.close("MetaData");
    let part = path.with_extension("dawproject.part");
    let result = pack(&part, &xml.finish(), &about.finish(), files);
    match result.and_then(|()| std::fs::rename(&part, path).map_err(FileError::from)) {
        Ok(()) => Ok(left_out.into_iter().collect()),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

fn pack(path: &Path, project: &str, about: &str, files: BTreeMap<String, Vec<u8>>) -> Result<(), FileError> {
    let mut zip = ZipWriter::new(BufWriter::new(File::create(path)?));
    let small = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored).large_file(true);
    for (name, text) in [(METADATA, about), (PROJECT, project)] {
        zip.start_file(name, small)?;
        zip.write_all(text.as_bytes())?;
    }
    for (name, data) in files {
        zip.start_file(name, stored)?;
        zip.write_all(&data)?;
    }
    zip.finish()?.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    Ok(())
}
