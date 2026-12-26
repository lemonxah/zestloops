use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use roxmltree::{Document, Node as Element};
use zip::ZipArchive;

use super::{OWN, OwnState, PROJECT, vst_preset};
use crate::automation::{Curve, ParamOwner, ParamTarget, Point};
use crate::file::{FileError, SampleData};
use crate::project::*;
use crate::sound::{BEATS, Sound};
use crate::time::{Meter, MeterChange, TICKS_PER_QUARTER, TICKS_PER_STEP, Tick};

const LONGEST: f64 = MAX_STEPS as f64 / 4.0;
const MOST_PARTS: usize = 10_000;
const LANES: usize = 8;

#[derive(Debug, Clone)]
pub struct Imported {
    pub project: Project,
    pub samples: SampleData,
    pub left_out: Vec<&'static str>,
}

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Beats,
    Seconds,
}

#[derive(Clone)]
struct Place {
    channel: Option<ChannelId>,
    track: TrackId,
    lane: Option<LaneId>,
    name: String,
    color: u32,
}

#[derive(Clone)]
struct Piece<'a, 'i> {
    start: f64,
    length: f64,
    offset: f64,
    fades: (f64, f64),
    gain: f32,
    pitch: f32,
    mute: bool,
    name: Option<String>,
    looped: Option<(f64, f64)>,
    unit: Unit,
    warps: Option<Element<'a, 'i>>,
    content: Element<'a, 'i>,
}

struct Reader<'a, 'i> {
    document: &'a Document<'i>,
    zip: ZipArchive<BufReader<File>>,
    path: &'a Path,
    is_own: bool,
    project: Project,
    samples: SampleData,
    channels: HashMap<&'a str, TrackId>,
    places: HashMap<&'a str, Place>,
    params: HashMap<&'a str, ParamTarget>,
    sounds: HashMap<String, SampleId>,
    patterns: HashMap<String, PatternId>,
    left_out: BTreeSet<&'static str>,
}

fn child<'a, 'i>(node: Element<'a, 'i>, name: &str) -> Option<Element<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

fn children<'a, 'i: 'a>(node: Element<'a, 'i>, name: &'static str) -> impl Iterator<Item = Element<'a, 'i>> {
    node.children().filter(move |c| c.has_tag_name(name))
}

fn number(node: Element, name: &str) -> Option<f64> {
    node.attribute(name)?.trim().parse().ok().filter(|v: &f64| v.is_finite())
}

fn is_on(node: Element, name: &str) -> bool {
    matches!(node.attribute(name), Some("true" | "1"))
}

fn switched(node: Element, name: &str, otherwise: bool) -> bool {
    child(node, name).and_then(|n| n.attribute("value")).map_or(otherwise, |v| v == "true" || v == "1")
}

fn color(node: Element) -> Option<u32> {
    let text = node.attribute("color")?.strip_prefix('#')?;
    u32::from_str_radix(text.get(..6)?, 16).ok()
}

fn level(node: Element, name: &str) -> Option<f64> {
    node.attribute(name)?.trim().parse().ok().filter(|v: &f64| !v.is_nan())
}

fn gain(value: f64, unit: Option<&str>) -> f32 {
    let linear = match unit {
        Some("decibel") => 10f64.powf(value / 20.0),
        Some("percent") => value / 100.0,
        _ => value,
    };
    (linear.max(0.0).sqrt() as f32).min(1.25)
}

fn side(value: f64, unit: Option<&str>, lowest: f64) -> f32 {
    let around = match unit {
        Some("percent") => value / 50.0 - 1.0,
        Some("linear") if lowest < 0.0 => value / -lowest,
        _ => value * 2.0 - 1.0,
    };
    around.clamp(-1.0, 1.0) as f32
}

fn unit_of(node: Element, name: &str, otherwise: Unit) -> Unit {
    match node.attribute(name) {
        Some("beats") => Unit::Beats,
        Some("seconds") => Unit::Seconds,
        _ => otherwise,
    }
}

fn ticks(beats: f64) -> Tick {
    (beats.max(0.0) * TICKS_PER_QUARTER as f64).round().min(u32::MAX as f64) as Tick
}

fn windows(from: f64, length: f64, looped: Option<(f64, f64)>) -> Vec<(f64, f64, f64)> {
    let mut parts = Vec::new();
    let (mut at, mut content) = (0.0, from);
    while at < length - 1e-6 && parts.len() < MOST_PARTS {
        let end = looped.filter(|l| content < l.1 - 1e-9).map_or(f64::INFINITY, |l| l.1);
        let part = (end - content).min(length - at);
        parts.push((content, content + part, at));
        at += part;
        content = looped.map_or(content + part, |l| l.0);
    }
    parts
}

impl<'a, 'i: 'a> Reader<'a, 'i> {
    fn beats(&self, value: f64, unit: Unit) -> f64 {
        match unit {
            Unit::Beats => value,
            Unit::Seconds => value * self.project.bpm / 60.0,
        }
    }

    fn file(&mut self, name: &str) -> Option<Vec<u8>> {
        let mut data = Vec::new();
        self.zip.by_name(name).ok()?.read_to_end(&mut data).ok()?;
        Some(data)
    }

    fn sound(&mut self, name: &str, external: bool) -> SampleId {
        if let Some(known) = self.sounds.get(name) {
            return *known;
        }
        let path = if external {
            self.path.parent().unwrap_or(Path::new("")).join(name)
        } else {
            self.path.join(name)
        };
        let data = if external { None } else { self.file(name) };
        let id = self.project.add_sample(path);
        if self.is_own
            && let Some(sample) = self.project.samples.iter_mut().find(|s| s.id == id)
            && let Some((number, rest)) = sample.name.split_once('-')
            && number.chars().all(|c| c.is_ascii_digit())
        {
            sample.name = rest.to_string();
        }
        if let Some(data) = data {
            self.samples.insert(id, data);
        }
        self.sounds.insert(name.into(), id);
        id
    }

    fn device(&mut self, node: Element<'a, 'i>) -> Option<Device> {
        let id = node.attribute("deviceID").unwrap_or_default();
        let name = node.attribute("name").or(node.attribute("deviceName")).unwrap_or("Plugin");
        let state = child(node, "State").and_then(|s| s.attribute("path"));
        let format = match node.tag_name().name() {
            "ClapPlugin" => "CLAP",
            "Vst3Plugin" => "VST3",
            "Vst2Plugin" => "VST2",
            "BuiltinDevice" if id.starts_with(OWN) => {
                let state: OwnState = serde_json::from_slice(&self.file(state?)?).ok()?;
                let mut device = state.device;
                let sounds: Vec<(SampleId, SampleId)> = state.sounds.iter().map(|(id, name)| (*id, self.sound(name, false))).collect();
                device.swap_samples(|id| sounds.iter().find(|s| s.0 == id).map(|s| s.1));
                if let Device::Patch(patch) = &mut device {
                    patch.repair();
                }
                return Some(device);
            }
            other => {
                self.left_out.insert("built-in devices of other programs");
                let kind = match other {
                    "Equalizer" => "eq",
                    "Compressor" => "compressor",
                    "NoiseGate" => "gate",
                    "Limiter" => "limiter",
                    _ => return None,
                };
                return Some(Device::built_in(kind));
            }
        };
        let data = state.and_then(|path| self.file(path));
        let data = match format {
            "CLAP" => data,
            "VST3" => data.and_then(|d| vst_preset::unpack(&d)),
            _ => None,
        };
        if data.is_none() {
            self.left_out.insert("the settings of some plugins");
        }
        Some(Device::Plugin(PluginRef {
            format: format.into(),
            uri: id.to_string(),
            name: name.into(),
            state: data.map(|d| STANDARD.encode(d).into()),
            ..PluginRef::default()
        }))
    }

    fn learn_params(&mut self, node: Element<'a, 'i>, owner: ParamOwner) {
        if !node.attribute("deviceID").is_some_and(|id| id.starts_with(OWN)) {
            return;
        }
        for param in child(node, "Parameters").into_iter().flat_map(|p| p.children()) {
            if let (Some(id), Some(name)) = (param.attribute("id"), param.attribute("name")) {
                self.params.insert(id, ParamTarget { owner, param: name.into() });
            }
        }
    }

    fn effects(&mut self, devices: &[Element<'a, 'i>], track: TrackId) {
        for node in devices {
            let Some(device) = self.device(*node) else { continue };
            let Some(slot) = self.project.add_effect(track, device) else { continue };
            if let Some(slot) = self.project.slot_mut(slot) {
                slot.enabled = switched(*node, "Enabled", true);
            }
            self.learn_params(*node, ParamOwner::Slot(slot));
        }
    }

    fn fader(&mut self, channel: Element<'a, 'i>, owner: ParamOwner) -> (f32, f32) {
        let mut learn = |name: &str, param: &str| {
            let node = child(channel, name)?;
            if let Some(id) = node.attribute("id") {
                self.params.insert(id, ParamTarget { owner, param: param.into() });
            }
            Some((level(node, "value")?, node.attribute("unit"), number(node, "min").unwrap_or(0.0)))
        };
        let volume = learn("Volume", "volume").map_or(1.0, |(v, unit, _)| gain(v, unit));
        let pan = learn("Pan", "pan").map_or(0.0, |(v, unit, lowest)| side(v, unit, lowest));
        (volume, pan)
    }

    fn mixer_track(&mut self, node: Element<'a, 'i>, channel: Element<'a, 'i>) -> TrackId {
        let is_master = channel.attribute("role") == Some("master");
        let name = node.attribute("name").unwrap_or("Track");
        let id = if is_master { self.project.master().id } else { self.project.add_track(name) };
        let (volume, pan) = self.fader(channel, ParamOwner::Track(id));
        if let Some(track) = self.project.track_mut(id) {
            (track.volume, track.pan) = (volume, pan);
            track.color = color(node).unwrap_or(track.color);
            (track.mute, track.solo) = (switched(channel, "Mute", false), is_on(channel, "solo"));
        }
        if let Some(name) = channel.attribute("id") {
            self.channels.insert(name, id);
        }
        id
    }

    fn structure(&mut self) {
        let document = self.document;
        let Some(structure) = child(document.root_element(), "Structure") else { return };
        let tracks: Vec<(Element, Element)> = structure
            .descendants()
            .filter(|n| n.has_tag_name("Track"))
            .filter_map(|n| Some((n, child(n, "Channel")?)))
            .chain(children(structure, "Channel").map(|c| (c, c)))
            .collect();
        let owner = |notes: Element<'a, 'i>| notes.ancestors().find_map(|n| n.attribute("track"));
        let mut with_notes: HashSet<&str> = document.descendants().filter(|n| n.has_tag_name("Notes")).filter_map(owner).collect();
        let only_notes = tracks.iter().filter(|t| t.0.attribute("contentType") == Some("notes"));
        with_notes.extend(only_notes.filter_map(|t| t.0.attribute("id")));
        let destinations: HashSet<&str> = tracks.iter().filter_map(|t| t.1.attribute("destination")).collect();
        let is_bus = |node: &Element, channel: &Element| {
            matches!(channel.attribute("role"), Some("master" | "effect" | "submix"))
                || channel.attribute("id").is_some_and(|id| destinations.contains(id))
                || node.attribute("contentType").is_some_and(|c| c.split_whitespace().any(|c| c == "tracks"))
        };
        let (buses, others): (Vec<_>, Vec<_>) = tracks.into_iter().partition(|(node, channel)| is_bus(node, channel));
        let mut made: Vec<(Element, TrackId)> = Vec::new();
        for (node, channel) in buses {
            let id = self.mixer_track(node, channel);
            made.push((channel, id));
            let devices: Vec<Element> = child(channel, "Devices").into_iter().flat_map(|d| d.children()).filter(|n| n.is_element()).collect();
            self.effects(&devices, id);
            self.remember(node, None, id);
        }
        for (node, channel) in others {
            let devices = child(channel, "Devices").into_iter().flat_map(|d| d.children()).filter(|n| n.is_element());
            let (instruments, effects): (Vec<Element>, Vec<Element>) =
                devices.partition(|d| d.attribute("deviceRole") == Some("instrument"));
            let is_notes = !instruments.is_empty() || node.attribute("id").is_some_and(|id| with_notes.contains(id));
            let bus = channel.attribute("destination").and_then(|d| self.channels.get(d)).copied();
            let bus = bus.filter(|b| *b != self.project.master().id && effects.is_empty() && child(channel, "Sends").is_none());
            let plain = |name: &str, value: f64| child(channel, name).and_then(|n| number(n, "value")).is_none_or(|v| v == value);
            let direct = bus.filter(|_| is_notes || plain("Volume", 1.0) && plain("Pan", 0.5) && !switched(channel, "Mute", false));
            let track = match direct {
                Some(track) => track,
                None => {
                    let id = self.mixer_track(node, channel);
                    made.push((channel, id));
                    self.effects(&effects, id);
                    id
                }
            };
            let instrument = is_notes.then(|| self.instrument(node, channel, instruments.first().copied(), track, direct.is_some()));
            self.remember(node, instrument, track);
        }
        for (channel, id) in made {
            self.route(channel, id);
        }
    }

    fn instrument(&mut self, node: Element<'a, 'i>, channel: Element<'a, 'i>, device: Option<Element<'a, 'i>>, track: TrackId, direct: bool) -> ChannelId {
        let made = device.and_then(|d| self.device(d)).unwrap_or_else(|| Device::built_in("synth"));
        let id = self.project.add_channel(node.attribute("name").unwrap_or("Channel"), made);
        let (volume, pan) = if direct { self.fader(channel, ParamOwner::ChannelMix(id)) } else { (1.0, 0.0) };
        if let Some(new) = self.project.channel_mut(id) {
            (new.track, new.volume, new.pan) = (track, volume, pan);
            new.color = color(node).unwrap_or(new.color);
            if direct {
                (new.mute, new.solo) = (switched(channel, "Mute", false), is_on(channel, "solo"));
            }
        }
        if let Some(device) = device {
            self.learn_params(device, ParamOwner::Channel(id));
        }
        id
    }

    fn remember(&mut self, node: Element<'a, 'i>, channel: Option<ChannelId>, track: TrackId) {
        if let Some(id) = node.attribute("id") {
            let name = node.attribute("name").unwrap_or("Track").to_string();
            let color = color(node).unwrap_or(0x7f7f7f);
            self.places.insert(id, Place { channel, track, lane: None, name, color });
        }
    }

    fn route(&mut self, channel: Element<'a, 'i>, id: TrackId) {
        let master = self.project.master().id;
        if id == master {
            return;
        }
        let find = |new: &Self, node: Element<'a, 'i>| node.attribute("destination").and_then(|d| new.channels.get(d)).copied();
        let main = find(self, channel);
        let sends: Vec<Element> = child(channel, "Sends").into_iter().flat_map(|s| children(s, "Send")).collect();
        let to_master = sends.iter().any(|s| find(self, *s) == Some(master));
        if main != Some(master) && (main.is_some() || to_master) {
            self.project.set_send(id, master, None);
        }
        if let Some(main) = main
            && !self.project.set_send(id, main, Some(1.0))
        {
            self.project.set_send(id, master, Some(1.0));
        }
        for send in sends {
            let Some(to) = find(self, send) else { continue };
            let level = child(send, "Volume").map_or(1.0, |v| gain(level(v, "value").unwrap_or(1.0), v.attribute("unit")));
            if switched(send, "Enable", true) && self.project.set_send(id, to, Some(level)) {
                let is_before = send.attribute("type") == Some("pre");
                let sends = self.project.track_mut(id).map(|t| &mut t.sends).into_iter().flatten();
                sends.filter(|s| s.to == to).for_each(|s| s.before = is_before);
            }
        }
    }

    fn lane(&mut self, track: &'a str) -> Option<LaneId> {
        let place = self.places.get(track)?;
        if let Some(lane) = place.lane {
            return Some(lane);
        }
        let (name, color) = (place.name.clone(), place.color);
        let lane = self.new_lane(name, color);
        if let Some(place) = self.places.get_mut(track) {
            place.lane = Some(lane);
        }
        Some(lane)
    }

    fn new_lane(&mut self, name: String, color: u32) -> LaneId {
        let id = self.project.add_lane();
        if let Some(lane) = self.project.lanes.last_mut() {
            (lane.name, lane.color) = (name, color);
        }
        id
    }

    fn pieces(&self, clip: Element<'a, 'i>, unit: Unit, depth: usize) -> Vec<Piece<'a, 'i>> {
        let linked = || clip.attribute("reference")
            .and_then(|id| self.document.descendants().find(|n| n.attribute("id") == Some(id)))
            .filter(|n| !n.descendants().any(|d| d.attribute("reference").is_some()));
        let Some(content) = clip.children().find(|c| c.is_element()).or_else(linked) else { return Vec::new() };
        let time = |name: &str, unit: Unit| number(clip, name).map(|v| self.beats(v, unit));
        let inside = unit_of(clip, "contentTimeUnit", unit);
        let offset = time("playStart", inside).unwrap_or(0.0).max(0.0);
        let looped = time("loopEnd", inside).map(|end| (time("loopStart", inside).unwrap_or(0.0), end)).filter(|l| l.1 - l.0 > 1e-3);
        let stop = time("playStop", inside).map(|stop| stop - offset);
        let length = time("duration", unit).or(stop).unwrap_or(f64::INFINITY);
        let fade = unit_of(clip, "fadeTimeUnit", unit);
        let start = time("time", unit).unwrap_or(0.0);
        let fade_in = time("fadeInTime", fade).unwrap_or(0.0);
        let before = (-fade_in).clamp(0.0, offset.min(start).max(0.0));
        let piece = Piece {
            start: start - before,
            length: length + before,
            offset: offset - before,
            fades: (fade_in.abs(), time("fadeOutTime", fade).unwrap_or(0.0).abs()),
            gain: 1.0,
            pitch: 0.0,
            mute: clip.attribute("enable") == Some("false"),
            name: clip.attribute("name").map(String::from),
            looped,
            unit: inside,
            warps: None,
            content,
        };
        self.unfold(piece, depth)
    }

    fn unfold(&self, piece: Piece<'a, 'i>, depth: usize) -> Vec<Piece<'a, 'i>> {
        let node = piece.content;
        let unit = unit_of(node, "timeUnit", piece.unit);
        match node.tag_name().name() {
            "Notes" => vec![Piece { unit, ..piece }],
            "Audio" => self.repeated(piece),
            "Warps" => match node.descendants().find(|d| d.has_tag_name("Audio")) {
                Some(audio) => self.repeated(Piece { warps: Some(node), content: audio, unit, ..piece }),
                None => Vec::new(),
            },
            "Lanes" if depth < 8 => {
                let steady = |name: &str| {
                    let points = children(node, "Points").find(|p| child(*p, "Target").and_then(|t| t.attribute("expression")) == Some(name));
                    points.and_then(|p| child(p, "RealPoint")).and_then(|p| number(p, "value")).map(|v| v as f32)
                };
                let (gain, pitch) = (steady("gain").unwrap_or(1.0), steady("transpose").unwrap_or(0.0));
                let content = node.children().filter(|c| c.is_element() && !c.has_tag_name("Points"));
                let inner = content.map(|content| Piece { content, unit, gain: piece.gain * gain, pitch: piece.pitch + pitch, ..piece.clone() });
                inner.flat_map(|piece| self.unfold(piece, depth + 1)).collect()
            }
            "Clips" if depth < 8 => {
                let inner: Vec<Piece> = children(node, "Clip").flat_map(|c| self.pieces(c, unit, depth + 1)).collect();
                let end = inner.iter().map(|p| p.start + p.length).fold(0.0, f64::max);
                let length = if piece.length.is_finite() { piece.length } else { end - piece.offset };
                let mut out = Vec::new();
                for (from, to, at) in windows(piece.offset, length, piece.looped) {
                    for inner in &inner {
                        let (start, end) = (inner.start.max(from), (inner.start + inner.length).min(to));
                        if end - start > 1e-6 {
                            out.push(Piece {
                                start: piece.start + at + start - from,
                                length: end - start,
                                offset: inner.offset + start - inner.start,
                                gain: inner.gain * piece.gain,
                                pitch: inner.pitch + piece.pitch,
                                mute: inner.mute || piece.mute,
                                name: inner.name.clone().or(piece.name.clone()),
                                ..inner.clone()
                            });
                        }
                    }
                }
                out
            }
            _ => Vec::new(),
        }
    }

    fn repeated(&self, piece: Piece<'a, 'i>) -> Vec<Piece<'a, 'i>> {
        let Some(looped) = piece.looped.filter(|_| piece.length.is_finite()) else { return vec![piece] };
        let parts = windows(piece.offset, piece.length, Some(looped));
        let last = parts.len().saturating_sub(1);
        let part = |(i, (from, to, at)): (usize, (f64, f64, f64))| Piece {
            start: piece.start + at,
            length: to - from,
            offset: from,
            looped: None,
            fades: (if i == 0 { piece.fades.0 } else { 0.0 }, if i == last { piece.fades.1 } else { 0.0 }),
            ..piece.clone()
        };
        parts.into_iter().enumerate().map(part).collect()
    }

    fn notes(&self, node: Element<'a, 'i>, unit: Unit) -> Vec<(f64, f64, Note)> {
        let mut notes = Vec::new();
        for note in children(node, "Note") {
            let (Some(time), Some(key)) = (number(note, "time"), number(note, "key")) else { continue };
            let length = self.beats(number(note, "duration").unwrap_or(0.25), unit);
            let start = self.beats(time, unit);
            let mut new = Note::new(0, 1, key.clamp(0.0, 127.0) as u8);
            new.release = number(note, "rel").filter(|r| *r > 0.0).map_or(0.0, |r| (r * 2.0 - 1.0).clamp(-1.0, 1.0)) as f32;
            new.velocity = number(note, "vel").unwrap_or(0.8).clamp(0.01, 1.0) as f32;
            let mut slides = Vec::new();
            for points in note.descendants().filter(|n| n.has_tag_name("Points")) {
                let values: Vec<(f64, f64, bool)> = children(points, "RealPoint")
                    .filter_map(|p| {
                        let hold = p.attribute("interpolation") != Some("linear");
                        Some((self.beats(number(p, "time")?, unit), number(p, "value")?, hold))
                    })
                    .collect();
                let Some(first) = values.first() else { continue };
                match child(points, "Target").and_then(|t| t.attribute("expression")) {
                    Some("pan") => new.pan = (first.1 * 2.0 - 1.0).clamp(-1.0, 1.0) as f32,
                    Some("transpose") => {
                        new.fine = (first.1 * 100.0).clamp(-100.0, 100.0) as f32;
                        for pair in values.windows(2).filter(|p| p[0].1 != p[1].1) {
                            let [from, to] = [pair[0], pair[1]];
                            let begins = if from.2 { to.0 } else { from.0 };
                            slides.push((begins, (to.0 - begins).max(0.01), key + to.1));
                        }
                    }
                    _ => {}
                }
            }
            notes.push((start, length, new));
            for (at, length, key) in slides {
                let whole = key.round().clamp(0.0, 127.0);
                let slide = Note { slide: true, fine: ((key - whole) * 100.0) as f32, ..Note::new(0, 1, whole as u8) };
                notes.push((start + at, length, slide));
            }
        }
        notes
    }

    fn pattern(&mut self, place: &Place, channel: ChannelId, name: Option<&str>, notes: Vec<Note>, length: f64) -> PatternId {
        let steps = ((length * 4.0 - 1e-6).ceil() as usize).clamp(1, MAX_STEPS);
        let key = format!("{} {steps} {notes:?}", channel.0);
        if let Some(known) = self.patterns.get(&key) {
            return *known;
        }
        let id = self.project.add_pattern();
        let count = self.patterns.len() + 1;
        if let Some(pattern) = self.project.pattern_mut(id) {
            pattern.steps = steps;
            pattern.color = place.color;
            pattern.name = name.filter(|n| !n.is_empty()).map_or_else(|| format!("{} {count}", place.name), String::from);
        }
        self.project.set_notes(id, channel, notes);
        self.patterns.insert(key, id);
        id
    }

    fn note_clip(&mut self, piece: &Piece<'a, 'i>, place: &Place, channel: ChannelId, lane: LaneId) {
        let notes = self.notes(piece.content, piece.unit);
        let end = notes.iter().map(|n| n.0 + n.1).fold(0.0, f64::max);
        let length = if piece.length.is_finite() { piece.length } else { (end - piece.offset).max(0.25) };
        let name = piece.name.as_deref();
        let real = |start: f64, length: f64, note: Note| Note { start: ticks(start), length: ticks(length).max(1), ..note };
        let whole = |beats: f64| ((beats * 4.0).round() - beats * 4.0).abs() < 1e-3;
        let simple = piece.looped.filter(|l| l.0.abs() < 1e-6 && whole(l.1) && l.1 <= LONGEST && piece.offset < l.1);
        if let Some((_, loop_end)) = simple {
            let inside = notes.into_iter().filter(|n| n.0 < loop_end - 1e-6);
            let notes = inside.map(|(at, length, note)| real(at, length.min(loop_end - at), note)).collect();
            let pattern = self.pattern(place, channel, name, notes, loop_end);
            self.place_clip(lane, piece, 0.0, length, ticks(piece.offset), ClipSource::Pattern(pattern));
            return;
        }
        let mut flat = Vec::new();
        for (from, to, at) in windows(piece.offset, length, piece.looped) {
            let inside = notes.iter().filter(|n| n.0 >= from - 1e-6 && n.0 < to - 1e-6);
            flat.extend(inside.map(|n| (n.0 - from + at, n.1.min(to - n.0), n.2)));
        }
        let mut from = 0.0;
        while from < length - 1e-6 {
            let part = (length - from).min(LONGEST);
            let inside = flat.iter().filter(|n| n.0 >= from - 1e-6 && n.0 < from + part - 1e-6);
            let notes: Vec<Note> = inside.map(|n| real(n.0 - from, n.1, n.2)).collect();
            if !notes.is_empty() {
                let pattern = self.pattern(place, channel, name, notes, part);
                self.place_clip(lane, piece, from, part, 0, ClipSource::Pattern(pattern));
            }
            from += part;
        }
    }

    fn place_clip(&mut self, lane: LaneId, piece: &Piece, at: f64, length: f64, offset: Tick, source: ClipSource) {
        let start = ticks(piece.start + at);
        let id = self.project.add_clip(lane, start, ticks(length).max(1), source);
        if let Some(clip) = self.project.clip_mut(id) {
            (clip.offset, clip.mute) = (offset, piece.mute);
        }
    }

    fn audio_clip(&mut self, piece: &Piece<'a, 'i>, place: &Place, lane: LaneId) {
        let Some(file) = child(piece.content, "File") else { return };
        let Some(path) = file.attribute("path") else { return };
        let seconds = number(piece.content, "duration").unwrap_or(0.0);
        let bpm = self.project.bpm;
        let mut sound = Sound { fade_in: ticks(piece.fades.0), fade_out: ticks(piece.fades.1), pitch: piece.pitch, ..Sound::default() };
        let mut whole = seconds * bpm / 60.0;
        let mut moved = 0.0;
        if let Some(warps) = piece.warps {
            let inside = unit_of(warps, "contentTimeUnit", Unit::Seconds);
            let to_seconds = |v: f64| if inside == Unit::Seconds { v } else { v * 60.0 / bpm };
            let points: Vec<(f64, f64)> = children(warps, "Warp")
                .filter_map(|w| Some((self.beats(number(w, "time")?, piece.unit), to_seconds(number(w, "contentTime")?))))
                .collect();
            if let (Some(first), Some(last)) = (points.first(), points.last())
                && last.0 > first.0
                && last.1 > first.1
            {
                let per_second = (last.0 - first.0) / (last.1 - first.1);
                let speed = bpm / 60.0 / per_second;
                moved = first.0 - first.1 * per_second;
                whole = seconds * per_second;
                sound.keep_pitch = !piece.content.attribute("algorithm").is_some_and(|a| a.contains("repitch") || a == "raw");
                let steps = whole.round();
                if (speed - 1.0).abs() > 1e-4 {
                    match BEATS.iter().find(|b| **b as f64 == steps && steps > 0.0 && (whole - steps).abs() < 1e-3) {
                        Some(beats) => sound.beats = *beats,
                        None => sound.speed = speed.clamp(0.05, 20.0) as f32,
                    }
                }
                let bent = |p: &(f64, f64)| (first.0 + (p.1 - first.1) * per_second - p.0).abs() > 0.02;
                if points.iter().any(bent) {
                    self.left_out.insert("stretching that changes inside an audio clip");
                }
            }
        }
        let offset = (piece.offset - moved).max(0.0);
        let length = if piece.length.is_finite() { piece.length } else { whole - offset };
        if length <= 0.0 {
            return;
        }
        let sample = self.sound(path, is_on(file, "external"));
        let source = ClipSource::Audio { sample, track: place.track, gain: piece.gain, sound };
        self.place_clip(lane, piece, 0.0, length, ticks(offset), source);
    }

    fn automation(&mut self, node: Element<'a, 'i>, unit: Unit) {
        let Some(target) = child(node, "Target") else { return };
        let tempo = || node.has_tag_name("TempoAutomation").then(|| ParamTarget { owner: ParamOwner::Project, param: "tempo".into() });
        let Some(target) = target.attribute("parameter").and_then(|id| self.params.get(id)).cloned().or_else(tempo) else {
            self.left_out.insert("automation of plugins and of some other controls");
            return;
        };
        let measure = node.attribute("unit");
        let convert = |value: f64| match (target.owner, target.param.as_str()) {
            (ParamOwner::Track(_) | ParamOwner::ChannelMix(_), "volume") => gain(value, measure),
            (ParamOwner::Track(_) | ParamOwner::ChannelMix(_), "pan") => side(value, measure, if measure == Some("linear") { -1.0 } else { 0.0 }),
            _ => value as f32,
        };
        let mut points: Vec<(Tick, f32, bool)> = Vec::new();
        for point in children(node, "RealPoint") {
            let (Some(time), Some(value)) = (number(point, "time"), level(point, "value")) else { continue };
            let hold = point.attribute("interpolation") != Some("linear");
            let tick = ticks(self.beats(time, unit)).max(points.last().map_or(0, |p| p.0));
            points.push((tick, convert(value), hold));
        }
        let (Some(first), Some(last)) = (points.first().map(|p| p.0), points.last().map(|p| p.0)) else { return };
        let owner = match target.owner {
            ParamOwner::Track(id) => self.project.track(id).map(|t| (t.name.clone(), t.color)),
            ParamOwner::Channel(id) | ParamOwner::ChannelMix(id) => self.project.channel(id).map(|c| (c.name.clone(), c.color)),
            ParamOwner::Slot(id) => {
                let track = self.project.tracks.iter().find(|t| t.slots.iter().any(|s| s.id == id));
                track.map(|t| (t.name.clone(), t.color))
            }
            _ => None,
        };
        let (owner, color) = owner.unwrap_or(("Song".into(), 0x7f7f7f));
        let name = format!("{owner} {}", target.param);
        let length = (last - first).max(TICKS_PER_STEP);
        let id = self.project.add_automation(&name, target, 0.0, length);
        if let Some(automation) = self.project.automation_mut(id) {
            let curve = |hold| if hold { Curve::Hold } else { Curve::Linear };
            automation.points = points.iter().map(|p| Point { tick: p.0 - first, value: p.1, curve: curve(p.2) }).collect();
        }
        let lane = self.new_lane(name, color);
        self.project.add_clip(lane, first, length, ClipSource::Automation(id));
    }

    fn timeline(&mut self, node: Element<'a, 'i>, track: Option<&'a str>, unit: Unit) {
        let track = node.attribute("track").or(track);
        let unit = unit_of(node, "timeUnit", unit);
        match node.tag_name().name() {
            "Lanes" => node.children().filter(|c| c.is_element()).for_each(|c| self.timeline(c, track, unit)),
            "Points" => self.automation(node, unit),
            "Clips" => {
                let pieces: Vec<Piece> = children(node, "Clip").flat_map(|c| self.pieces(c, unit, 0)).collect();
                let is_moved = |p: &Element| !p.ancestors().any(|a| a.has_tag_name("Note")) && !child(*p, "Target").is_some_and(|t| matches!(t.attribute("expression"), Some("gain" | "transpose")));
                if node.descendants().any(|p| p.has_tag_name("Points") && is_moved(&p)) {
                    self.left_out.insert("automation inside clips");
                }
                self.put(pieces, track);
            }
            "Notes" | "Audio" | "Warps" => {
                let piece = Piece {
                    start: 0.0,
                    length: f64::INFINITY,
                    offset: 0.0,
                    fades: (0.0, 0.0),
                    gain: 1.0,
                    pitch: 0.0,
                    mute: false,
                    name: None,
                    looped: None,
                    unit,
                    warps: None,
                    content: node,
                };
                let pieces = self.unfold(piece, 0);
                self.put(pieces, track);
            }
            _ => {}
        }
    }

    fn put(&mut self, pieces: Vec<Piece<'a, 'i>>, track: Option<&'a str>) {
        let Some(track) = track else { return };
        for piece in pieces {
            let Some(lane) = self.lane(track) else { return };
            let Some(place) = self.places.get(track).cloned() else { return };
            match (piece.content.tag_name().name(), place.channel) {
                ("Notes", Some(channel)) => self.note_clip(&piece, &place, channel, lane),
                ("Audio", _) => self.audio_clip(&piece, &place, lane),
                _ => {}
            }
        }
    }

    fn transport(&mut self) {
        let Some(transport) = child(self.document.root_element(), "Transport") else { return };
        if let Some(tempo) = child(transport, "Tempo") {
            self.project.bpm = number(tempo, "value").unwrap_or(120.0).clamp(crate::time::MIN_BPM, crate::time::MAX_BPM);
            if let Some(id) = tempo.attribute("id") {
                self.params.insert(id, ParamTarget { owner: ParamOwner::Project, param: "tempo".into() });
            }
        }
        if let Some(meter) = child(transport, "TimeSignature").and_then(meter_of) {
            self.project.meter = meter;
        }
    }

    fn arrangement(&mut self) {
        let Some(arrangement) = child(self.document.root_element(), "Arrangement") else { return };
        for node in arrangement.children().filter(|n| n.is_element()) {
            let unit = unit_of(node, "timeUnit", Unit::Beats);
            match node.tag_name().name() {
                "Lanes" => self.timeline(node, None, Unit::Beats),
                "TempoAutomation" => self.automation(node, unit),
                "Markers" => {
                    for marker in children(node, "Marker") {
                        let tick = ticks(self.beats(number(marker, "time").unwrap_or(0.0), unit));
                        self.project.markers.push(Marker { tick, name: marker.attribute("name").unwrap_or_default().into() });
                    }
                    self.project.markers.sort_by_key(|m| m.tick);
                }
                "TimeSignatureAutomation" => {
                    for point in children(node, "TimeSignaturePoint") {
                        let Some(meter) = meter_of(point) else { continue };
                        match ticks(self.beats(number(point, "time").unwrap_or(0.0), unit)) {
                            0 => self.project.meter = meter,
                            tick => self.project.meters.push(MeterChange { tick, meter }),
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn meter_of(node: Element) -> Option<Meter> {
    Some(Meter::new(number(node, "numerator")? as u32, number(node, "denominator")? as u32))
}

pub fn read(path: &Path) -> Result<Imported, FileError> {
    let mut zip = ZipArchive::new(BufReader::new(File::open(path)?))?;
    let mut text = String::new();
    zip.by_name(PROJECT)?.read_to_string(&mut text)?;
    let document = Document::parse(&text).map_err(|e| FileError::Damaged(e.to_string()))?;
    let root = document.root_element();
    if !root.has_tag_name("Project") {
        return Err(FileError::Damaged("project.xml holds no project".into()));
    }
    let mut project = Project::empty();
    project.lanes.clear();
    let first = project.patterns[0].id;
    project.name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut reader = Reader {
        document: &document,
        zip,
        path,
        is_own: child(root, "Application").and_then(|a| a.attribute("name")) == Some("ZestStepper"),
        project,
        samples: SampleData::new(),
        channels: HashMap::new(),
        places: HashMap::new(),
        params: HashMap::new(),
        sounds: HashMap::new(),
        patterns: HashMap::new(),
        left_out: BTreeSet::new(),
    };
    reader.transport();
    reader.structure();
    reader.arrangement();
    if child(root, "Scenes").is_some_and(|s| s.children().any(|c| c.is_element())) {
        reader.left_out.insert("scenes");
    }
    let Reader { mut project, samples, left_out, .. } = reader;
    if project.patterns.len() > 1 {
        project.patterns.retain(|p| p.id != first);
    }
    while project.lanes.len() < LANES {
        project.add_lane();
    }
    project.repair();
    Ok(Imported { project, samples, left_out: left_out.into_iter().collect() })
}
