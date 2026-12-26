use zeststepper_dsp::{ParamSpec, Scale, device};
use zeststepper_engine::controller::PART;
use zeststepper_engine::{PluginOwner, Plugins};
use zeststepper_model::patch::split_param;
use zeststepper_model::sound::BEATS;
use zeststepper_model::{
    Channel, ChannelId, ClipSource, Device, ModulatorId, Order, ParamOwner, ParamTarget, Project, SlotId, Sound, Source,
    TICKS_PER_QUARTER, TICKS_PER_STEP, Tick, TrackId, Wave,
};

use crate::notes::key_name;

pub const VOLUME: ParamSpec = ParamSpec::linear("volume", "Volume", (0.0, 1.25), 1.0, "");
pub const CHANNEL_VOLUME: ParamSpec = ParamSpec::linear("volume", "Volume", (0.0, 1.25), 0.78, "");
pub const PAN: ParamSpec = ParamSpec::linear("pan", "Pan", (-1.0, 1.0), 0.0, "");
pub const WIDTH: ParamSpec = ParamSpec::linear("width", "Stereo width", (0.0, 2.0), 1.0, "");
pub const MIX: ParamSpec = ParamSpec::linear("mix", "Mix", (0.0, 1.0), 1.0, "");
pub const TEMPO: ParamSpec = ParamSpec::linear("tempo", "Tempo", (20.0, 400.0), 120.0, "BPM");
pub const SWING: ParamSpec = ParamSpec::linear("swing", "Swing", (0.0, 1.0), 0.0, "");
pub const CLIP: &[ParamSpec] = &[
    ParamSpec::linear("gain", "Volume", (-60.0, 12.0), 0.0, "dB"),
    ParamSpec::linear("pitch", "Pitch", (-24.0, 24.0), 0.0, "st"),
    ParamSpec::choice("beats", "Length", LENGTHS, 0),
    ParamSpec::toggle("keep_pitch", "Keep pitch", true),
    ParamSpec::toggle("reverse", "Reverse", false),
    ParamSpec::new("fade_in", "Fade in", (0.0, 16.0), 0.0, "beats", Scale::Curved),
    ParamSpec::new("fade_out", "Fade out", (0.0, 16.0), 0.0, "beats", Scale::Curved),
    ParamSpec::new("speed", "Speed", (25.0, 400.0), 100.0, "%", Scale::Log),
];
const LENGTHS: &[&str] = &[
    "Its own", "1 beat", "2 beats", "3 beats", "4 beats", "6 beats", "8 beats", "12 beats", "16 beats", "24 beats",
    "32 beats", "64 beats", "128 beats",
];
const SEND: &str = "send:";
const ORDERS: &[&str] = &["Off", "Up", "Down", "Up and down", "As played", "Random", "Whole chord"];
const WAVES: &[&str] = &["Sine", "Triangle", "Saw", "Square", "Random steps", "Random drift"];
const LENGTH_NAMES: &[&str] = &[
    "1/4 step", "1/3 step", "1/2 step", "2/3 step", "1 step", "1 1/3 steps", "1 1/2 steps", "2 steps", "3 steps", "4 steps",
    "6 steps", "8 steps", "16 steps",
];
const LENGTH_TICKS: [Tick; 13] = [60, 80, 120, 160, 240, 320, 360, 480, 720, 960, 1440, 1920, 3840];

pub const PLAYER: &[ParamSpec] = &[
    ParamSpec::linear("swing", "Swing", (0.0, 1.0), 1.0, ""),
    ParamSpec::choice("arp", "Arpeggio", ORDERS, 0),
    ParamSpec::choice("arp_step", "Speed", LENGTH_NAMES, 4),
    ParamSpec::integer("arp_octaves", "Octaves", (1.0, 5.0), 1.0, ""),
    ParamSpec::percent("arp_gate", "Note length", 80.0),
    ParamSpec::integer("echo", "Echoes", (0.0, 16.0), 0.0, ""),
    ParamSpec::choice("echo_time", "Time", LENGTH_NAMES, 8),
    ParamSpec::percent("echo_level", "Level", 60.0),
    ParamSpec::integer("echo_keys", "Pitch", (-12.0, 12.0), 0.0, "st"),
    ParamSpec::integer("low_key", "Lowest", (0.0, 127.0), 0.0, ""),
    ParamSpec::integer("high_key", "Highest", (0.0, 127.0), 127.0, ""),
    ParamSpec::integer("shift", "Transpose", (-48.0, 48.0), 0.0, "st"),
];

pub const LFO: &[ParamSpec] = &[
    ParamSpec::choice("wave", "Shape", WAVES, 0),
    ParamSpec::new("quarters", "Length", (0.0625, 128.0), 4.0, "beats", Scale::Log),
    ParamSpec::percent("phase", "Start", 0.0),
    ParamSpec::percent("skew", "Lean", 50.0),
];

pub const FOLLOW: &[ParamSpec] = &[
    ParamSpec::new("attack", "Attack", (0.1, 1000.0), 5.0, "ms", Scale::Log),
    ParamSpec::new("release", "Release", (1.0, 5000.0), 150.0, "ms", Scale::Log),
];

pub const NOTE: &[ParamSpec] = &[ParamSpec::linear("glide", "Glide", (0.0, 2000.0), 0.0, "ms")];

pub const DEPTH: ParamSpec = ParamSpec::linear("depth", "Amount", (-100.0, 100.0), 25.0, "%");

fn nearest_length(ticks: Tick) -> f32 {
    let near = (0..LENGTH_TICKS.len()).min_by_key(|i| LENGTH_TICKS[*i].abs_diff(ticks));
    near.unwrap_or(4) as f32
}

fn length_of(value: f32) -> Tick {
    LENGTH_TICKS.get(value.max(0.0) as usize).copied().unwrap_or(TICKS_PER_STEP)
}

fn player_value(channel: &Channel, id: &str) -> f32 {
    let (arp, echo) = (&channel.arp, &channel.echo);
    match id {
        "swing" => channel.swing,
        "arp" => Order::ALL.iter().position(|o| *o == arp.order).unwrap_or(0) as f32,
        "arp_step" => nearest_length(arp.step),
        "arp_octaves" => arp.octaves as f32,
        "arp_gate" => arp.gate * 100.0,
        "echo" => echo.count as f32,
        "echo_time" => nearest_length(echo.time),
        "echo_level" => echo.level * 100.0,
        "low_key" => channel.zone.low as f32,
        "high_key" => channel.zone.high as f32,
        "shift" => channel.zone.shift as f32,
        _ => echo.keys as f32,
    }
}

fn set_player(channel: &mut Channel, id: &str, value: f32) {
    let (arp, echo) = (&mut channel.arp, &mut channel.echo);
    match id {
        "swing" => channel.swing = value,
        "arp" => arp.order = Order::ALL.get(value as usize).copied().unwrap_or_default(),
        "arp_step" => arp.step = length_of(value),
        "arp_octaves" => arp.octaves = value as u8,
        "arp_gate" => arp.gate = value / 100.0,
        "echo" => echo.count = value as u8,
        "echo_time" => echo.time = length_of(value),
        "echo_level" => echo.level = value / 100.0,
        "low_key" => channel.zone.low = value as u8,
        "high_key" => channel.zone.high = value as u8,
        "shift" => channel.zone.shift = value as i8,
        _ => echo.keys = value as i8,
    }
}

fn modulator_param(project: &Project, id: ModulatorId, param: &str) -> Option<(ParamSpec, f32)> {
    let modulator = project.modulator(id)?;
    if param == "depth" {
        return Some((DEPTH, modulator.depth * 100.0));
    }
    let spec = LFO.iter().chain(FOLLOW).chain(NOTE).find(|s| s.id == param)?;
    let value = match (modulator.source, param) {
        (Source::Lfo { wave, .. }, "wave") => Wave::ALL.iter().position(|w| *w == wave)? as f32,
        (Source::Lfo { quarters, .. }, "quarters") => quarters,
        (Source::Lfo { phase, .. }, "phase") => phase * 100.0,
        (Source::Lfo { skew, .. }, "skew") => skew * 100.0,
        (Source::Follow { attack, .. }, "attack") => attack * 1000.0,
        (Source::Follow { release, .. }, "release") => release * 1000.0,
        (Source::Note { glide, .. }, "glide") => glide * 1000.0,
        _ => return None,
    };
    Some((*spec, value))
}

fn set_modulator(project: &mut Project, id: ModulatorId, param: &str, value: f32) {
    let Some(modulator) = project.modulators.iter_mut().find(|m| m.id == id) else { return };
    match (&mut modulator.source, param) {
        (_, "depth") => modulator.depth = value / 100.0,
        (Source::Lfo { wave, .. }, "wave") => *wave = Wave::ALL.get(value as usize).copied().unwrap_or_default(),
        (Source::Lfo { quarters, .. }, "quarters") => *quarters = value,
        (Source::Lfo { phase, .. }, "phase") => *phase = value / 100.0,
        (Source::Lfo { skew, .. }, "skew") => *skew = value / 100.0,
        (Source::Follow { attack, .. }, "attack") => *attack = value / 1000.0,
        (Source::Follow { release, .. }, "release") => *release = value / 1000.0,
        (Source::Note { glide, .. }, "glide") => *glide = value / 1000.0,
        _ => {}
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub spec: ParamSpec,
    pub value: f32,
}

impl Param {
    pub fn text(&self) -> String {
        let is_mixer = self.spec.unit.is_empty() && !matches!(self.spec.scale, Scale::Toggle | Scale::Choice(_));
        match if is_mixer || self.spec.id == "tempo" { self.spec.id.trim_start_matches('@') } else { "" } {
            "volume" | "level" if self.value <= 0.0 => "-inf dB".into(),
            "volume" | "level" => decibels(40.0 * self.value.log10()),
            "pan" if self.value.abs() < 0.005 => "Centre".into(),
            "pan" => format!("{:.0}% {}", self.value.abs() * 100.0, if self.value < 0.0 { "left" } else { "right" }),
            "width" | "swing" | "mix" => format!("{:.0}%", self.value * 100.0),
            "tempo" => format!("{:.2} BPM", self.value),
            "low" | "high" if self.spec.id.starts_with('@') => key_name(self.value as u8),
            "low_key" | "high_key" => key_name(self.value as u8),
            _ => self.spec.text(self.value),
        }
    }
}

fn decibels(value: f32) -> String {
    if value.abs() < 0.05 { "0.0 dB".into() } else { format!("{value:+.1} dB") }
}

pub fn target(owner: ParamOwner, param: &str) -> ParamTarget {
    ParamTarget { owner, param: param.into() }
}

pub fn channel_mix(id: ChannelId, param: &str) -> ParamTarget {
    target(ParamOwner::ChannelMix(id), param)
}

pub fn track(id: TrackId, param: &str) -> ParamTarget {
    target(ParamOwner::Track(id), param)
}

pub fn slot(id: SlotId, param: &str) -> ParamTarget {
    target(ParamOwner::Slot(id), param)
}

pub fn send(from: TrackId, to: TrackId) -> ParamTarget {
    target(ParamOwner::Track(from), &format!("{SEND}{}", to.0))
}

fn send_target(param: &str) -> Option<TrackId> {
    param.strip_prefix(SEND)?.parse().ok().map(TrackId)
}

pub fn can_automate(target: &ParamTarget) -> bool {
    match target.owner {
        ParamOwner::Clip(_) | ParamOwner::Modulator(_) => false,
        ParamOwner::ChannelMix(_) => matches!(target.param.as_str(), "volume" | "pan"),
        _ => true,
    }
}

pub fn can_modulate(target: &ParamTarget) -> bool {
    can_automate(target) && target.owner != ParamOwner::Project
}

fn device_param(device_: &Device, id: &str, owner: PluginOwner, plugins: &Plugins) -> Option<Param> {
    match device_ {
        Device::BuiltIn { kind, params, .. } => {
            let kind = device(kind)?;
            let spec = kind.params[kind.param(id)?];
            Some(Param { name: spec.name.into(), spec, value: params.get(id).copied().unwrap_or(spec.default) })
        }
        Device::Plugin(_) => {
            let index: usize = id.parse().ok()?;
            let plugin = plugins.get(owner)?;
            let info = plugin.params.iter().find(|p| p.index == index)?;
            let scale = if info.is_toggle { Scale::Toggle } else { Scale::Linear };
            let max = if info.max > info.min { info.max } else { info.min + 1.0 };
            let spec = ParamSpec::new("", "", (info.min, max), info.default, "", scale);
            Some(Param { name: info.name.clone(), spec, value: plugin.value(index).unwrap_or(info.value) })
        }
        Device::Patch(patch) => {
            let (part, inner) = split_param(id)?;
            let found = patch.part(part)?;
            if let Some(index) = PART.iter().position(|s| s.id == inner) {
                let spec = PART[index];
                return Some(Param { name: spec.name.into(), spec, value: found.mix.value(index) });
            }
            device_param(&found.device, inner, owner.with_part(part), plugins)
        }
    }
}

pub fn get(project: &Project, plugins: &Plugins, target: &ParamTarget) -> Option<Param> {
    let of = |spec: ParamSpec, value: f32| Some(Param { name: spec.name.into(), spec, value });
    match target.owner {
        ParamOwner::Modulator(id) => {
            let (spec, value) = modulator_param(project, id, &target.param)?;
            of(spec, value)
        }
        ParamOwner::Project if target.param == "tempo" => of(TEMPO, project.bpm as f32),
        ParamOwner::Project if target.param == "swing" => of(SWING, project.swing),
        ParamOwner::Project => None,
        ParamOwner::ChannelMix(id) => {
            let channel = project.channel(id)?;
            match target.param.as_str() {
                "volume" => of(CHANNEL_VOLUME, channel.volume),
                "pan" => of(PAN, channel.pan),
                other => of(*PLAYER.iter().find(|s| s.id == other)?, player_value(channel, other)),
            }
        }
        ParamOwner::Track(id) => {
            let track = project.track(id)?;
            match target.param.as_str() {
                "volume" => of(VOLUME, track.volume),
                "pan" => of(PAN, track.pan),
                "width" => of(WIDTH, track.width),
                other => {
                    let to = send_target(other)?;
                    let level = track.sends.iter().find(|s| s.to == to).map_or(0.0, |s| s.level);
                    let spec = ParamSpec::linear("level", "Send level", (0.0, 1.25), 1.0, "");
                    let name = format!("{} to {}", track.name, project.track(to)?.name);
                    Some(Param { name, spec, value: level })
                }
            }
        }
        ParamOwner::Channel(id) => {
            device_param(&project.channel(id)?.device, &target.param, PluginOwner::Channel(id), plugins)
        }
        ParamOwner::Slot(id) => {
            let slot = project.slot(id)?;
            if target.param == "slot_mix" {
                return of(MIX, slot.mix);
            }
            device_param(&slot.device, &target.param, PluginOwner::Slot(id), plugins)
        }
        ParamOwner::Clip(id) => {
            let ClipSource::Audio { gain, sound, .. } = project.clips.iter().find(|c| c.id == id)?.source else { return None };
            let spec = CLIP.iter().find(|s| s.id == target.param)?;
            let beats = |ticks: Tick| ticks as f32 / TICKS_PER_QUARTER as f32;
            let value = match spec.id {
                "gain" => 20.0 * gain.max(1e-3).log10(),
                "pitch" => sound.pitch,
                "speed" => sound.speed * 100.0,
                "beats" => BEATS.iter().position(|b| *b == sound.beats).unwrap_or(0) as f32,
                "keep_pitch" => sound.keep_pitch as u32 as f32,
                "reverse" => sound.reverse as u32 as f32,
                "fade_in" => beats(sound.fade_in),
                _ => beats(sound.fade_out),
            };
            of(*spec, spec.clamp(value))
        }
    }
}

fn set_device(device: &mut Device, id: &str, value: f32) {
    match device {
        Device::BuiltIn { params, .. } => {
            params.insert(id.into(), value);
        }
        Device::Plugin(plugin) => {
            if let Ok(index) = id.parse::<usize>() {
                match plugin.params.iter_mut().find(|p| p.0 == index) {
                    Some(known) => known.1 = value,
                    None => plugin.params.push((index, value)),
                }
            }
        }
        Device::Patch(patch) => {
            let Some((part, inner)) = split_param(id) else { return };
            let Some(part) = patch.part_mut(part) else { return };
            match PART.iter().position(|s| s.id == inner) {
                Some(index) => part.mix.set(index, value),
                None => set_device(&mut part.device, inner, value),
            }
        }
    }
}

pub fn set_clip(param: &str, value: f32, gain: &mut f32, sound: &mut Sound) {
    let ticks = |beats: f32| (beats * TICKS_PER_QUARTER as f32).round() as Tick;
    match param {
        "gain" => *gain = if value <= -60.0 { 0.0 } else { 10f32.powf(value / 20.0) },
        "pitch" => sound.pitch = value,
        "speed" => sound.speed = value / 100.0,
        "beats" => sound.beats = BEATS.get(value as usize).copied().unwrap_or(0),
        "keep_pitch" => sound.keep_pitch = value > 0.5,
        "reverse" => sound.reverse = value > 0.5,
        "fade_in" => sound.fade_in = ticks(value),
        "fade_out" => sound.fade_out = ticks(value),
        _ => {}
    }
}

pub fn set(project: &mut Project, target: &ParamTarget, value: f32) {
    match target.owner {
        ParamOwner::Project if target.param == "tempo" => {
            project.bpm = (value as f64 * 100.0).round() / 100.0;
        }
        ParamOwner::Project => project.swing = value,
        ParamOwner::Modulator(id) => set_modulator(project, id, &target.param, value),
        ParamOwner::Clip(id) => project.fit_clip(id, 0.0, |gain, sound| set_clip(&target.param, value, gain, sound)),
        ParamOwner::ChannelMix(id) => {
            if let Some(channel) = project.channel_mut(id) {
                match target.param.as_str() {
                    "volume" => channel.volume = value,
                    "pan" => channel.pan = value,
                    other => set_player(channel, other, value),
                }
            }
        }
        ParamOwner::Track(id) => {
            if let Some(to) = send_target(&target.param) {
                project.set_send(id, to, Some(value));
            } else if let Some(track) = project.track_mut(id) {
                match target.param.as_str() {
                    "volume" => track.volume = value,
                    "pan" => track.pan = value,
                    _ => track.width = value,
                }
            }
        }
        ParamOwner::Channel(id) => {
            if let Some(channel) = project.channel_mut(id) {
                set_device(&mut channel.device, &target.param, value);
            }
        }
        ParamOwner::Slot(id) => {
            if let Some(slot) = project.slot_mut(id) {
                match target.param.as_str() {
                    "slot_mix" => slot.mix = value,
                    param => set_device(&mut slot.device, param, value),
                }
            }
        }
    }
}

pub fn owner_name(project: &Project, target: &ParamTarget) -> String {
    match target.owner {
        ParamOwner::Project => "Song".into(),
        ParamOwner::Clip(_) => "Clip".into(),
        ParamOwner::Modulator(_) => "Modulator".into(),
        ParamOwner::Channel(id) | ParamOwner::ChannelMix(id) => {
            project.channel(id).map_or_else(String::new, |c| format!("{}{}", c.name, part_name(&c.device, &target.param)))
        }
        ParamOwner::Track(id) => project.track(id).map_or_else(String::new, |t| t.name.clone()),
        ParamOwner::Slot(id) => {
            let track = project.tracks.iter().find(|t| t.slots.iter().any(|s| s.id == id));
            let slot = project.slot(id).map(|s| format!("{}{}", device_name(&s.device), part_name(&s.device, &target.param))).unwrap_or_default();
            format!("{} {slot}", track.map_or("", |t| t.name.as_str()))
        }
    }
}

fn part_name(device: &Device, param: &str) -> String {
    let Device::Patch(patch) = device else { return String::new() };
    let part = split_param(param).and_then(|p| patch.part(p.0));
    part.map_or_else(String::new, |p| format!(" {}", crate::pads::part_title(p)))
}

pub fn device_name(device_: &Device) -> String {
    match device_ {
        Device::BuiltIn { kind, .. } => device(kind).map_or(kind.as_str(), |k| k.name).into(),
        Device::Plugin(plugin) => plugin.name.clone(),
        Device::Patch(patch) => if patch.pads { "Drum Pads" } else { "Patch" }.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_parameters_are_not_shown_like_mixer_controls() {
        let text = |spec: ParamSpec, value: f32| Param { name: String::new(), spec, value }.text();
        assert_eq!(text(VOLUME, 1.0), "0.0 dB");
        assert_eq!(text(PAN, -0.5), "50% left");
        assert_eq!(text(WIDTH, 1.5), "150%");
        assert_eq!((ORDERS.len(), WAVES.len(), LENGTH_NAMES.len()), (Order::ALL.len(), Wave::ALL.len(), LENGTH_TICKS.len()));
        assert!(Order::ALL.iter().zip(ORDERS).all(|(o, n)| o.name() == *n) && Wave::ALL.iter().zip(WAVES).all(|(w, n)| w.name() == *n));
        for kind in zeststepper_dsp::DEVICES {
            for spec in kind.params {
                assert_eq!(text(*spec, spec.default), spec.text(spec.default), "{} {}", kind.id, spec.id);
            }
        }
    }
}
