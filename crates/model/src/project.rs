use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::automation::{Automation, ParamTarget};
use crate::modulator::Modulator;
use crate::play::{Arp, Echo, Zone};
use crate::sound::Sound;
use crate::time::{Meter, MeterChange, MeterMap, TICKS_PER_STEP, Tick};

pub const FORMAT_VERSION: u32 = 1;
pub const MAX_TRACKS: usize = 500;
pub const MAX_SLOTS: usize = 25;
pub const MAX_STEPS: usize = 2048;
pub const DEFAULT_KEY: u8 = 60;

macro_rules! ids {
    ($($name:ident),*) => {
        $(
            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
            #[serde(transparent)]
            pub struct $name(pub u64);
        )*
    };
}

ids!(ChannelId, PatternId, TrackId, SlotId, LaneId, ClipId, SampleId, AutomationId, ModulatorId);

pub type Params = BTreeMap<String, f32>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginRef {
    pub format: String,
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub info: Arc<serde_json::Value>,
    #[serde(default)]
    pub state: Option<Arc<str>>,
    #[serde(default)]
    pub params: Vec<(usize, f32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeps_time: Option<bool>,
    #[serde(skip)]
    pub turn: u64,
}

impl PluginRef {
    pub fn keeps_time(&self) -> bool {
        self.keeps_time.unwrap_or_else(|| self.name.starts_with("ZestKeys"))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Device {
    BuiltIn {
        kind: String,
        #[serde(default)]
        params: Params,
        #[serde(default)]
        sample: Option<SampleId>,
    },
    Plugin(PluginRef),
    Patch(crate::patch::Patch),
}

impl Device {
    pub fn built_in(kind: &str) -> Self {
        Self::BuiltIn { kind: kind.into(), params: Params::new(), sample: None }
    }

    pub fn sampler(sample: SampleId) -> Self {
        Self::BuiltIn { kind: "sampler".into(), params: Params::new(), sample: Some(sample) }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub id: ChannelId,
    pub name: String,
    pub color: u32,
    pub device: Device,
    pub volume: f32,
    pub pan: f32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    pub track: TrackId,
    #[serde(default = "one")]
    pub swing: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outs: Vec<ChannelOut>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mono_outs: bool,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub cut: u8,
    #[serde(default)]
    pub also: Vec<ChannelId>,
    #[serde(default)]
    pub arp: Arp,
    #[serde(default)]
    pub echo: Echo,
    #[serde(default, skip_serializing_if = "Zone::is_whole")]
    pub zone: Zone,
}

impl Channel {
    pub fn new(id: ChannelId, name: &str, device: Device, track: TrackId) -> Self {
        Self {
            id,
            name: name.into(),
            color: 0,
            device,
            volume: 0.78,
            pan: 0.0,
            mute: false,
            solo: false,
            track,
            swing: 1.0,
            outs: Vec::new(),
            mono_outs: false,
            group: String::new(),
            cut: 0,
            also: Vec::new(),
            arp: Arp::default(),
            echo: Echo::default(),
            zone: Zone::default(),
        }
    }
}

fn one() -> f32 {
    1.0
}

fn is_one(value: &f32) -> bool {
    *value == 1.0
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub start: Tick,
    pub length: Tick,
    pub key: u8,
    pub velocity: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub fine: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slide: bool,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub chance: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mute: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub release: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cutoff: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub resonance: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub x: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub y: f32,
}

impl Note {
    pub fn new(start: Tick, length: Tick, key: u8) -> Self {
        Self {
            start,
            length,
            key,
            velocity: 0.8,
            pan: 0.0,
            fine: 0.0,
            slide: false,
            chance: 1.0,
            mute: false,
            release: 0.0,
            cutoff: 0.0,
            resonance: 0.0,
            x: 0.0,
            y: 0.0,
        }
    }

    pub fn step(index: usize) -> Self {
        Self::new(index as Tick * TICKS_PER_STEP, TICKS_PER_STEP, DEFAULT_KEY)
    }

    pub fn end(&self) -> Tick {
        self.start.saturating_add(self.length)
    }

    pub fn step_index(&self) -> usize {
        (self.start / TICKS_PER_STEP) as usize
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    pub id: PatternId,
    pub name: String,
    pub color: u32,
    pub steps: usize,
    pub notes: BTreeMap<ChannelId, Vec<Note>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub repeats: BTreeMap<ChannelId, usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<Arc<Automation>>,
}

impl Pattern {
    pub fn length(&self) -> Tick {
        self.steps as Tick * TICKS_PER_STEP
    }

    pub fn notes_of(&self, channel: ChannelId) -> &[Note] {
        self.notes.get(&channel).map_or(&[], Vec::as_slice)
    }

    pub fn repeat_of(&self, channel: ChannelId) -> usize {
        self.repeats.get(&channel).copied().unwrap_or(self.steps).clamp(1, self.steps.max(1))
    }

    pub fn played(&self, channel: ChannelId) -> Vec<Note> {
        let repeat = self.repeat_of(channel) as Tick * TICKS_PER_STEP;
        let turns = self.length().div_ceil(repeat);
        let once = || self.notes_of(channel).iter().filter(|n| !n.mute && n.start < repeat);
        let all = (0..turns).flat_map(|turn| once().map(move |n| Note { start: n.start + turn * repeat, ..*n }));
        all.filter(|n| n.start < self.length()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.notes.values().all(Vec::is_empty)
    }

    pub fn step(&self, channel: ChannelId, step: usize) -> Option<&Note> {
        self.notes_of(channel).iter().find(|n| n.step_index() == step)
    }

    pub fn is_steps_only(&self, channel: ChannelId) -> bool {
        self.notes_of(channel).iter().all(|n| n.key == DEFAULT_KEY && n.length <= TICKS_PER_STEP)
    }

    pub fn last_step(&self) -> usize {
        self.notes
            .values()
            .flatten()
            .map(|n| (n.end().max(n.start + 1)).div_ceil(TICKS_PER_STEP) as usize)
            .max()
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectSlot {
    pub id: SlotId,
    pub device: Device,
    pub enabled: bool,
    pub mix: f32,
    #[serde(default)]
    pub sidechain: Option<TrackId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goes_to: Option<TrackSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comes_from: Option<TrackSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only_in: Vec<PatternId>,
}

impl EffectSlot {
    pub fn new(id: SlotId, device: Device) -> Self {
        Self { id, device, enabled: true, mix: 1.0, sidechain: None, goes_to: None, comes_from: None, only_in: Vec::new() }
    }

    pub fn works_in(&self, pattern: PatternId) -> bool {
        self.only_in.is_empty() || self.only_in.contains(&pattern)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Send {
    pub to: TrackId,
    pub level: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub before: bool,
}

impl Send {
    pub fn new(to: TrackId, level: f32) -> Self {
        Self { to, level, before: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelOut {
    pub number: u8,
    pub track: TrackId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackSource {
    pub name: String,
    pub left: usize,
    pub right: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixerTrack {
    pub id: TrackId,
    pub name: String,
    pub color: u32,
    pub volume: f32,
    pub pan: f32,
    #[serde(default = "one")]
    pub width: f32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub invert: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub takes_in: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gives_out: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub armed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiet_in: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<TrackSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<SampleId>,
    pub slots: Vec<EffectSlot>,
    pub sends: Vec<Send>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    pub id: LaneId,
    pub name: String,
    pub color: u32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inside: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ClipSource {
    Pattern(PatternId),
    Audio {
        sample: SampleId,
        track: TrackId,
        gain: f32,
        #[serde(default)]
        sound: Sound,
    },
    Automation(AutomationId),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: ClipId,
    pub lane: LaneId,
    pub start: Tick,
    pub length: Tick,
    #[serde(default)]
    pub offset: Tick,
    #[serde(default)]
    pub mute: bool,
    pub source: ClipSource,
}

impl Clip {
    pub fn end(&self) -> Tick {
        self.start.saturating_add(self.length)
    }
}

impl ClipSource {
    pub fn audio(sample: SampleId, track: TrackId) -> Self {
        Self::Audio { sample, track, gain: 1.0, sound: Sound::default() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub tick: Tick,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Arrangement {
    pub name: String,
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub loop_region: Option<(Tick, Tick)>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub meters: Vec<MeterChange>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlLink {
    pub channel: u8,
    pub controller: u8,
    pub target: ParamTarget,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SampleRef {
    pub id: SampleId,
    pub name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub embedded: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub format_version: u32,
    pub name: String,
    pub bpm: f64,
    pub meter: Meter,
    pub swing: f32,
    pub channels: Vec<Channel>,
    pub patterns: Vec<Arc<Pattern>>,
    pub tracks: Vec<MixerTrack>,
    pub lanes: Vec<Lane>,
    pub clips: Vec<Clip>,
    pub automations: Vec<Arc<Automation>>,
    pub samples: Vec<SampleRef>,
    #[serde(default)]
    pub loop_region: Option<(Tick, Tick)>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub controls: Vec<ControlLink>,
    #[serde(default)]
    pub meters: Vec<MeterChange>,
    #[serde(default)]
    pub arrangements: Vec<Arrangement>,
    #[serde(default = "first_arrangement")]
    pub arrangement: String,
    #[serde(default)]
    pub modulators: Vec<Modulator>,
    #[serde(default)]
    pub crossfade: bool,
    #[serde(default)]
    pub bay_session: Option<String>,
    pub next_id: u64,
}

pub(crate) fn first_arrangement() -> String {
    "Arrangement 1".into()
}

impl Default for Project {
    fn default() -> Self {
        Self::empty()
    }
}

impl Project {
    pub fn channel(&self, id: ChannelId) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id)
    }

    pub fn channel_mut(&mut self, id: ChannelId) -> Option<&mut Channel> {
        self.channels.iter_mut().find(|c| c.id == id)
    }

    pub fn pattern(&self, id: PatternId) -> Option<&Arc<Pattern>> {
        self.patterns.iter().find(|p| p.id == id)
    }

    pub fn pattern_mut(&mut self, id: PatternId) -> Option<&mut Pattern> {
        self.patterns.iter_mut().find(|p| p.id == id).map(Arc::make_mut)
    }

    pub fn track(&self, id: TrackId) -> Option<&MixerTrack> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: TrackId) -> Option<&mut MixerTrack> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    pub fn master(&self) -> &MixerTrack {
        &self.tracks[0]
    }

    pub fn slot(&self, id: SlotId) -> Option<&EffectSlot> {
        self.tracks.iter().flat_map(|t| &t.slots).find(|s| s.id == id)
    }

    pub fn slot_mut(&mut self, id: SlotId) -> Option<&mut EffectSlot> {
        self.tracks.iter_mut().flat_map(|t| &mut t.slots).find(|s| s.id == id)
    }

    pub fn clip_mut(&mut self, id: ClipId) -> Option<&mut Clip> {
        self.clips.iter_mut().find(|c| c.id == id)
    }

    pub fn automation(&self, id: AutomationId) -> Option<&Arc<Automation>> {
        self.automations.iter().find(|a| a.id == id)
    }

    pub fn automation_mut(&mut self, id: AutomationId) -> Option<&mut Automation> {
        self.automations.iter_mut().find(|a| a.id == id).map(Arc::make_mut)
    }

    pub fn sample(&self, id: SampleId) -> Option<&SampleRef> {
        self.samples.iter().find(|s| s.id == id)
    }

    pub fn meter_map(&self) -> MeterMap {
        MeterMap::new(self.meter, &self.meters)
    }

    pub fn modulator(&self, id: ModulatorId) -> Option<&Modulator> {
        self.modulators.iter().find(|m| m.id == id)
    }

    pub fn lane_parent(&self, id: LaneId) -> Option<&Lane> {
        let at = self.lanes.iter().position(|l| l.id == id)?;
        self.lanes[at].inside.then(|| self.lanes[..at].iter().rev().find(|l| !l.inside)).flatten()
    }

    pub fn lane_group(&self, id: LaneId) -> &[Lane] {
        let Some(at) = self.lanes.iter().position(|l| l.id == id) else { return &[] };
        let first = self.lanes[..=at].iter().rposition(|l| !l.inside).unwrap_or(0);
        let count = self.lanes[first + 1..].iter().take_while(|l| l.inside).count();
        &self.lanes[first..=first + count]
    }

    pub fn takes_beside(&self, id: ClipId) -> Vec<ClipId> {
        let is_audio = |c: &&Clip| matches!(c.source, ClipSource::Audio { .. });
        let Some(clip) = self.clips.iter().find(|c| c.id == id).filter(is_audio) else { return Vec::new() };
        let group = self.lane_group(clip.lane);
        let beside = |c: &&Clip| c.lane != clip.lane && group.iter().any(|l| l.id == c.lane) && c.start < clip.end() && clip.start < c.end();
        self.clips.iter().filter(is_audio).filter(beside).map(|c| c.id).collect()
    }

    pub fn is_lane_heard(&self, id: LaneId) -> bool {
        let own = self.lanes.iter().find(|l| l.id == id).is_some_and(|l| !l.mute);
        own && self.lane_parent(id).is_none_or(|l| !l.mute)
    }

    pub fn is_lane_shown(&self, id: LaneId) -> bool {
        self.lane_parent(id).is_none_or(|l| !l.folded)
    }

    pub fn has_inside(&self, id: LaneId) -> bool {
        let at = self.lanes.iter().position(|l| l.id == id);
        at.is_some_and(|at| !self.lanes[at].inside && self.lanes.get(at + 1).is_some_and(|l| l.inside))
    }

    pub fn song_length(&self) -> Tick {
        self.clips.iter().map(Clip::end).max().unwrap_or(0)
    }
}
