use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use rtrb::{Consumer, Producer, RingBuffer};
use zeststepper_dsp::common::Smooth;
use zeststepper_dsp::{ParamSpec, Scale, create_effect, create_instrument, device};
use zeststepper_model::patch::{CHOKES, PartMix, Patch, split_param};
use zeststepper_model::{Channel, ChannelId, ChannelOut, Device, MixerTrack, ParamOwner, ParamTarget, PatternId, Project, SlotId, TempoMap, TrackId};

use crate::bank::SampleBank;
use crate::crew::Plan;
use crate::engine::{Engine, LiveNote, Message, Reply, TAP};
use crate::graph::{
    ChannelNode, EffectNode, Focus, Gate, Graph, InstrumentNode, KeyInput, Mix, MixParam, Origin, OutNode, ParamRef, FeedNode, SlotNode,
    StereoDelay, TrackNode, TrackPorts, stereo,
};
use crate::insert::{self, Insert};
use crate::patch::{PartDevice, PatchNode, delays, device_index, mix_index};
use crate::plugins::{Notify, PluginNotice, PluginOwner, Plugins};
use crate::score::{PlayMode, Resolver, compile};
use crate::shared::{Meter, Shared};

#[derive(Default)]
pub struct Heard {
    pub notes: Vec<(ChannelId, LiveNote)>,
    pub controls: Vec<[u8; 3]>,
    pub pads: Vec<u8>,
    pub round_trips: Vec<(SlotId, Option<u32>)>,
    pub plugins: Vec<PluginNotice>,
}

const QUEUE: usize = 16_384;

#[derive(Debug, Clone, PartialEq)]
struct DeviceShape {
    kind: String,
    version: u64,
    latency: usize,
}

#[derive(Debug, Clone, PartialEq)]
struct ChannelShape {
    id: ChannelId,
    device: DeviceShape,
    track: TrackId,
    outs: Vec<ChannelOut>,
    mono_outs: bool,
    cut: u8,
    also: Vec<ChannelId>,
}

#[derive(Debug, Clone, PartialEq)]
struct SlotShape {
    id: SlotId,
    device: DeviceShape,
    key: Option<TrackId>,
    is_gated: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct TrackShape {
    id: TrackId,
    slots: Vec<SlotShape>,
    sends: Vec<(TrackId, bool)>,
    ports: (bool, bool, bool),
}

#[derive(Debug, Clone, PartialEq, Default)]
struct Shape {
    channels: Vec<ChannelShape>,
    tracks: Vec<TrackShape>,
}

#[derive(Default)]
struct Layout {
    shape: Shape,
    channels: HashMap<ChannelId, u32>,
    tracks: HashMap<TrackId, u32>,
    slots: HashMap<SlotId, (u32, u32)>,
    sends: HashMap<(TrackId, TrackId), (u32, u32)>,
    params: Vec<(ParamRef, f32)>,
}

impl Layout {
    fn gate(&self, id: SlotId) -> Option<(u32, u32)> {
        self.slots.get(&id).copied().filter(|(t, s)| self.shape.tracks[*t as usize].slots[*s as usize].is_gated)
    }
}

pub struct Controller {
    rate: f32,
    offline: bool,
    messages: Producer<Message>,
    replies: Consumer<Reply>,
    pub shared: Arc<Shared>,
    pub plugins: Plugins,
    project: Option<Arc<Project>>,
    mode: Option<PlayMode>,
    looping: bool,
    layout: Layout,
    channel_meters: HashMap<ChannelId, Arc<Meter>>,
    track_meters: HashMap<TrackId, Arc<Meter>>,
    live_channel: Option<ChannelId>,
    bank_version: u64,
    focus: Option<(TrackId, Option<SlotId>)>,
    pub tap: Consumer<[f32; 4]>,
    pub tempo: TempoMap,
}

fn processing_order(project: &Project) -> Vec<&MixerTrack> {
    let mut order: Vec<&MixerTrack> = Vec::with_capacity(project.tracks.len());
    let mut left: Vec<&MixerTrack> = project.tracks.iter().skip(1).collect();
    while !left.is_empty() {
        let waits = |track: &MixerTrack| {
            let fed = left.iter().any(|t| t.id != track.id && t.sends.iter().any(|s| s.to == track.id));
            fed || track.slots.iter().filter_map(|s| s.sidechain).any(|k| left.iter().any(|t| t.id == k && k != track.id))
        };
        let (ready, rest): (Vec<_>, Vec<_>) = left.iter().copied().partition(|t| !waits(t));
        if ready.is_empty() {
            order.extend(rest);
            break;
        }
        order.extend(ready);
        left = rest;
    }
    order.extend(project.tracks.first());
    order
}

struct Feed {
    from: usize,
    send: usize,
}

fn feeds(order: &[&MixerTrack]) -> Vec<Vec<Feed>> {
    let mut feeds: Vec<Vec<Feed>> = order.iter().map(|_| Vec::new()).collect();
    for (from, track) in order.iter().enumerate() {
        for (send, to) in track.sends.iter().enumerate() {
            let to = order.iter().position(|t| t.id == to.to).unwrap_or(order.len() - 1);
            if to > from {
                feeds[to].push(Feed { from, send });
            }
        }
    }
    feeds
}

fn plan(graph: &Graph) -> Plan {
    let count = graph.channels.len();
    let needs = |track: &TrackNode| {
        let keys = track.slots.iter().filter_map(|s| s.key.as_ref()).map(|k| k.track);
        let tracks = track.feeds.iter().map(|f| f.from).chain(keys).map(|i| count + i);
        let mut needs: Vec<usize> = track.channels.iter().map(|c| c.0).chain(tracks).collect();
        needs.sort_unstable();
        needs.dedup();
        needs
    };
    let needs: Vec<Vec<usize>> = graph.channels.iter().map(|_| Vec::new()).chain(graph.tracks.iter().map(needs)).collect();
    Plan::new(&needs, |i| graph.channels.get(i).is_some_and(|c| matches!(c.device, InstrumentNode::Plugin(_))))
}

fn audible_channels(project: &Project) -> impl Fn(ChannelId) -> bool + '_ {
    let solo = project.channels.iter().any(|c| c.solo);
    move |id| project.channel(id).is_some_and(|c| if solo { c.solo } else { !c.mute })
}

fn audible_tracks(project: &Project) -> HashMap<TrackId, bool> {
    let solo: Vec<TrackId> = project.tracks.iter().skip(1).filter(|t| t.solo).map(|t| t.id).collect();
    let audible = |track: &MixerTrack| {
        let chosen = solo.is_empty()
            || track.id == project.tracks[0].id
            || solo.iter().any(|s| project.reaches(*s, track.id) || project.reaches(track.id, *s));
        chosen && (!track.mute || track.solo)
    };
    project.tracks.iter().map(|t| (t.id, audible(t))).collect()
}

impl Controller {
    pub fn new(rate: f32, program: Option<PathBuf>, notify: Notify, offline: bool) -> (Self, Engine) {
        let (messages, message_rx) = RingBuffer::new(QUEUE);
        let (reply_tx, replies) = RingBuffer::new(1024);
        let shared = Shared::new();
        let (tap_tx, tap) = RingBuffer::new(TAP);
        let engine = Engine::new(rate, message_rx, reply_tx, tap_tx, shared.clone());
        let new = Self {
            rate,
            offline,
            messages,
            replies,
            shared,
            plugins: Plugins::new(program, rate, notify),
            project: None,
            mode: None,
            looping: !offline,
            layout: Layout::default(),
            channel_meters: HashMap::new(),
            track_meters: HashMap::new(),
            live_channel: None,
            bank_version: 0,
            focus: None,
            tap,
            tempo: TempoMap::constant(120.0),
        };
        (new, engine)
    }

    pub fn rate(&self) -> f32 {
        self.rate
    }

    pub fn track_index(&self, id: TrackId) -> Option<usize> {
        self.layout.tracks.get(&id).map(|i| *i as usize)
    }

    pub fn channel_meter(&self, id: ChannelId) -> Option<&Arc<Meter>> {
        self.channel_meters.get(&id)
    }

    pub fn track_meter(&self, id: TrackId) -> Option<&Arc<Meter>> {
        self.track_meters.get(&id)
    }

    fn device_shape(&self, device_: &Device, owner: PluginOwner, samples: &SampleBank) -> DeviceShape {
        match device_ {
            Device::BuiltIn { kind, params, .. } if kind == insert::KIND => {
                let way = params.get(insert::DELAY).copied().unwrap_or(0.0);
                let latency = if self.offline || owner.part().is_some() { 0 } else { way as usize };
                DeviceShape { kind: kind.clone(), version: 0, latency }
            }
            Device::BuiltIn { kind, sample, .. } => {
                let loaded = sample.and_then(|id| samples.get(&id));
                let latency = zeststepper_dsp::latency(kind, self.rate);
                DeviceShape { kind: kind.clone(), version: loaded.map_or(0, |s| Arc::as_ptr(s) as u64), latency }
            }
            Device::Plugin(plugin) => {
                let known = self.plugins.get(owner);
                DeviceShape {
                    kind: format!("{} {}", plugin.format, plugin.uri),
                    version: known.map_or(0, |p| p.generation),
                    latency: known.map_or(0, |p| p.latency),
                }
            }
            Device::Patch(patch) => {
                let parts = self.part_shapes(patch, owner, samples);
                let latencies: Vec<usize> = parts.iter().map(|p| p.latency).collect();
                let ids: Vec<(u32, bool)> = patch.parts.iter().map(|p| (p.id, p.plays)).collect();
                DeviceShape {
                    kind: format!("patch {ids:?} {parts:?} {:?}", patch.wires),
                    version: 0,
                    latency: delays(patch, &latencies).total,
                }
            }
        }
    }

    fn part_shapes(&self, patch: &Patch, owner: PluginOwner, samples: &SampleBank) -> Vec<DeviceShape> {
        patch.parts.iter().map(|p| self.device_shape(&p.device, owner.with_part(p.id), samples)).collect()
    }

    fn patch(&self, patch: &Patch, owner: PluginOwner, samples: &SampleBank) -> Box<PatchNode> {
        let latencies: Vec<usize> = self.part_shapes(patch, owner, samples).iter().map(|p| p.latency).collect();
        let make = |(part, latency): (&zeststepper_model::patch::Part, &usize)| {
            let owner = owner.with_part(part.id);
            if part.plays {
                return PartDevice::Plays(self.instrument(&part.device, owner, samples));
            }
            PartDevice::Changes(Box::new(SlotNode {
                id: 0,
                gate: None,
                origin: Origin::Moved,
                device: self.effect(&part.device, owner, samples),
                mix: Smooth::new(if part.mix.on { part.mix.mix } else { 0.0 }, self.rate),
                dry_delay: StereoDelay::new(*latency),
                key: None,
            }))
        };
        let devices = patch.parts.iter().zip(&latencies).map(make).collect();
        let mut node = PatchNode::new(patch, devices, &latencies, self.rate);
        for part in patch.parts.iter().enumerate() {
            part_params(part, &mut |index, value| node.set_param(index as usize, value));
        }
        Box::new(node)
    }

    fn outs(&self, channel: &Channel) -> Vec<ChannelOut> {
        let plugin = self.plugins.get(PluginOwner::Channel(channel.id));
        let count = plugin.map_or(0, |p| p.output_groups(channel));
        channel.outs.iter().filter(|o| o.number > 0 && (o.number as usize) < count).copied().collect()
    }

    fn has_mono_outs(&self, channel: &Channel) -> bool {
        self.plugins.get(PluginOwner::Channel(channel.id)).is_some_and(|p| p.has_mono_outs(channel))
    }

    fn shape(&self, project: &Project, order: &[&MixerTrack], samples: &SampleBank) -> Shape {
        let channels = project.channels.iter().map(|c| ChannelShape {
            id: c.id,
            device: self.device_shape(&c.device, PluginOwner::Channel(c.id), samples),
            track: c.track,
            outs: self.outs(c),
            mono_outs: self.has_mono_outs(c),
            cut: c.cut,
            also: c.also.clone(),
        });
        let tracks = order.iter().map(|t| TrackShape {
            id: t.id,
            slots: t
                .slots
                .iter()
                .map(|s| SlotShape {
                    id: s.id,
                    device: self.device_shape(&s.device, PluginOwner::Slot(s.id), samples),
                    key: s.sidechain,
                    is_gated: !s.only_in.is_empty() || self.layout.gate(s.id).is_some(),
                })
                .collect(),
            sends: t.sends.iter().map(|s| (s.to, s.before)).collect(),
            ports: (t.takes_in, t.gives_out, t.quiet_in),
        });
        Shape { channels: channels.collect(), tracks: tracks.collect() }
    }

    fn params(project: &Project, order: &[&MixerTrack]) -> Vec<(ParamRef, f32)> {
        let mut params = Vec::new();
        let channel_on = audible_channels(project);
        let track_on = audible_tracks(project);
        for (i, channel) in project.channels.iter().enumerate() {
            let mix = |param| ParamRef::ChannelMix(i as u32, param);
            params.push((mix(MixParam::Volume), channel.volume));
            params.push((mix(MixParam::Pan), channel.pan));
            params.push((mix(MixParam::Audible), channel_on(channel.id) as u32 as f32));
            built_in_params(&channel.device, |index, value| params.push((ParamRef::Channel(i as u32, index), value)));
        }
        for (i, track) in order.iter().enumerate() {
            let at = i as u32;
            let mix = |param| ParamRef::Track(at, param);
            params.push((mix(MixParam::Volume), track.volume));
            params.push((mix(MixParam::Pan), track.pan));
            params.push((mix(MixParam::Width), track.width));
            params.push((mix(MixParam::Audible), track_on.get(&track.id).copied().unwrap_or(true) as u32 as f32));
            params.push((mix(MixParam::Sign), if track.invert { -1.0 } else { 1.0 }));
            for (s, slot) in track.slots.iter().enumerate() {
                params.push((ParamRef::SlotMix(at, s as u32), if slot.enabled { slot.mix } else { 0.0 }));
                built_in_params(&slot.device, |index, value| params.push((ParamRef::Slot(at, s as u32, index), value)));
            }
        }
        for (to, feeds) in feeds(order).iter().enumerate() {
            let level = |feed: &Feed| order[feed.from].sends[feed.send].level;
            params.extend(feeds.iter().enumerate().map(|(i, feed)| (ParamRef::Send(to as u32, i as u32), level(feed))));
        }
        params
    }

    fn build_graph(&self, project: &Project, order: &[&MixerTrack], shape: &Shape, samples: &SampleBank) -> Graph {
        let old = &self.layout;
        let index_of = |id: TrackId| order.iter().position(|t| t.id == id).unwrap_or(order.len() - 1);
        let mut graph = Graph { offline: self.offline, ..Graph::default() };
        let mut arrivals = vec![0usize; order.len()];
        let mut outputs = vec![0usize; order.len()];
        for channel in &shape.channels {
            for track in channel.outs.iter().map(|o| o.track).chain([channel.track]) {
                let at = index_of(track);
                arrivals[at] = arrivals[at].max(channel.device.latency);
            }
        }
        for (i, track) in shape.tracks.iter().enumerate() {
            let mut before = 0;
            for slot in &track.slots {
                if let Some(from) = slot.key.map(index_of).filter(|k| *k < i) {
                    arrivals[i] = arrivals[i].max(outputs[from].saturating_sub(before));
                }
                before += slot.device.latency;
            }
            outputs[i] = arrivals[i] + before;
            for to in track.sends.iter().map(|s| index_of(s.0)).filter(|to| *to > i) {
                arrivals[to] = arrivals[to].max(outputs[i]);
            }
        }
        for (channel, shape) in project.channels.iter().zip(&shape.channels) {
            let known = old.channels.get(&channel.id).copied().map(|i| i as usize);
            let kept = known.filter(|i| old.shape.channels[*i].device == shape.device);
            let track = index_of(channel.track);
            graph.channels.push(ChannelNode {
                origin: kept.map_or(Origin::New(()), Origin::Kept),
                device: match kept {
                    Some(_) => InstrumentNode::Silent,
                    None => self.instrument(&channel.device, PluginOwner::Channel(channel.id), samples),
                },
                track,
                cut: channel.cut,
                also: channel.also.iter().filter_map(|id| project.channels.iter().position(|c| c.id == *id)).map(|i| i as u32).collect(),
                mix: Mix::new(self.rate),
                delay: StereoDelay::new(arrivals[track] - shape.device.latency),
                meter: self.channel_meters.get(&channel.id).cloned().unwrap_or_default(),
                buffer: stereo(),
                outs: shape
                    .outs
                    .iter()
                    .map(|out| OutNode {
                        number: out.number as usize,
                        mix: Mix::new(self.rate),
                        delay: StereoDelay::new(arrivals[index_of(out.track)] - shape.device.latency),
                        buffer: stereo(),
                    })
                    .collect(),
                mono_outs: shape.mono_outs,
                sends_midi: sends_midi(&channel.device),
                rendered: 0,
                is_heard: false,
            });
        }
        let feeds = feeds(order);
        let channels_into = |track: TrackId| {
            let into = |(at, channel): (usize, &ChannelShape)| {
                let main = (index_of(channel.track) == index_of(track)).then_some((at, None));
                let outs: Vec<_> = channel.outs.iter().enumerate().filter(|(_, o)| o.track == track).map(|(i, _)| (at, Some(i))).collect();
                main.into_iter().chain(outs)
            };
            shape.channels.iter().enumerate().flat_map(into).collect()
        };
        for (i, (track, shape)) in order.iter().zip(&shape.tracks).enumerate() {
            let mut before = 0;
            let mut slots = Vec::new();
            for (slot, slot_shape) in track.slots.iter().zip(&shape.slots) {
                let kept = old.slots.get(&slot.id).copied().map(|(t, s)| (t as usize, s as usize));
                let kept = kept.filter(|(t, s)| old.shape.tracks[*t].slots[*s].device == slot_shape.device);
                let key = slot.sidechain.map(&index_of).filter(|from| *from < i).map(|from| KeyInput {
                    track: from,
                    delay: StereoDelay::new((arrivals[i] + before).saturating_sub(outputs[from])),
                });
                slots.push(SlotNode {
                    id: slot.id.0,
                    gate: slot_shape.is_gated.then(|| Gate::new(arrivals[i] + before, slot_shape.device.latency, self.rate)),
                    origin: kept.map_or(Origin::New(()), |(t, s)| Origin::KeptSlot(t, s)),
                    device: match kept {
                        Some(_) => EffectNode::Pass,
                        None => self.effect(&slot.device, PluginOwner::Slot(slot.id), samples),
                    },
                    mix: Smooth::new(if slot.enabled { slot.mix } else { 0.0 }, self.rate),
                    dry_delay: StereoDelay::new(slot_shape.device.latency),
                    key,
                });
                before += slot_shape.device.latency;
            }
            let feeds = feeds[i].iter().map(|feed| {
                let send = &order[feed.from].sends[feed.send];
                FeedNode {
                    from: feed.from,
                    before: send.before,
                    gain: Smooth::new(send.level * send.level, self.rate),
                    delay: StereoDelay::new(arrivals[i].saturating_sub(outputs[feed.from])),
                }
            });
            graph.tracks.push(TrackNode {
                origin: old.tracks.get(&track.id).map_or(Origin::New(()), |i| Origin::Kept(*i as usize)),
                slots,
                channels: channels_into(track.id),
                feeds: feeds.collect(),
                mix: Mix::new(self.rate),
                audio_delay: arrivals[i],
                latency: outputs[i],
                id: track.id.0,
                ports: TrackPorts::new(track.takes_in, track.gives_out),
                quiet_in: track.quiet_in,
                meter: self.track_meters.get(&track.id).cloned().unwrap_or_default(),
                buffer: stereo(),
                early: track.sends.iter().any(|s| s.before).then(stereo),
                heard: stereo(),
            });
        }
        graph.cuts = graph.channels.iter().map(|c| c.cut).collect();
        graph.plan = plan(&graph);
        graph.latency = outputs.last().copied().unwrap_or(0);
        graph
    }

    fn instrument(&self, device: &Device, owner: PluginOwner, samples: &SampleBank) -> InstrumentNode {
        match device {
            Device::BuiltIn { kind, sample, .. } => {
                let sample = sample.and_then(|id| samples.get(&id)).cloned();
                match create_instrument(kind, self.rate, sample) {
                    Some(mut new) => {
                        built_in_params(device, |i, v| new.set_param(i as usize, v));
                        InstrumentNode::BuiltIn(new)
                    }
                    None => InstrumentNode::Silent,
                }
            }
            Device::Plugin(_) => {
                let plugin = self.plugins.get(owner).and_then(|p| p.device(self.offline));
                plugin.map_or(InstrumentNode::Silent, InstrumentNode::Plugin)
            }
            Device::Patch(patch) => InstrumentNode::Patch(self.patch(patch, owner, samples)),
        }
    }

    fn effect(&self, device: &Device, owner: PluginOwner, samples: &SampleBank) -> EffectNode {
        match device {
            Device::BuiltIn { kind, .. } if kind == insert::KIND => {
                if self.offline || owner.part().is_some() {
                    return EffectNode::Pass;
                }
                let mut new = Insert::new(self.rate);
                built_in_params(device, |i, v| new.set_param(i as usize, v));
                EffectNode::Insert(Box::new(new))
            }
            Device::BuiltIn { kind, sample, .. } => {
                let sample = sample.and_then(|id| samples.get(&id)).cloned();
                match create_effect(kind, self.rate, sample) {
                    Some(mut new) => {
                        built_in_params(device, |i, v| new.set_param(i as usize, v));
                        new.reset();
                        EffectNode::BuiltIn(new)
                    }
                    None => EffectNode::Pass,
                }
            }
            Device::Plugin(_) => {
                let plugin = self.plugins.get(owner).and_then(|p| p.device(self.offline));
                plugin.map_or(EffectNode::Pass, EffectNode::Plugin)
            }
            Device::Patch(patch) => EffectNode::Patch(self.patch(patch, owner, samples)),
        }
    }

    fn resolve(layout: &Layout, project: &Project, target: &ParamTarget) -> Option<(ParamRef, f32)> {
        let mix = |param: &str| match param {
            "volume" => Some(MixParam::Volume),
            "pan" => Some(MixParam::Pan),
            "width" => Some(MixParam::Width),
            _ => None,
        };
        let device_param = |device_: &Device, make: &dyn Fn(u32) -> ParamRef| {
            device_value(device_, &target.param).map(|(index, value)| (make(index), value))
        };
        match target.owner {
            ParamOwner::Project | ParamOwner::Clip(_) | ParamOwner::Modulator(_) => None,
            ParamOwner::Channel(id) => {
                let at = *layout.channels.get(&id)?;
                device_param(&project.channel(id)?.device, &|index| ParamRef::Channel(at, index))
            }
            ParamOwner::ChannelMix(id) => {
                let channel = project.channel(id)?;
                let param = mix(&target.param).filter(|p| *p != MixParam::Width)?;
                let value = if param == MixParam::Pan { channel.pan } else { channel.volume };
                Some((ParamRef::ChannelMix(*layout.channels.get(&id)?, param), value))
            }
            ParamOwner::Track(id) => {
                let track = project.track(id)?;
                if let Some(to) = target.param.strip_prefix("send:") {
                    let to = TrackId(to.parse().ok()?);
                    let level = track.sends.iter().find(|s| s.to == to)?.level;
                    let (to, feed) = *layout.sends.get(&(id, to))?;
                    return Some((ParamRef::Send(to, feed), level));
                }
                let param = mix(&target.param)?;
                let value = match param {
                    MixParam::Pan => track.pan,
                    MixParam::Width => track.width,
                    _ => track.volume,
                };
                Some((ParamRef::Track(*layout.tracks.get(&id)?, param), value))
            }
            ParamOwner::Slot(id) => {
                let (t, s) = *layout.slots.get(&id)?;
                let slot = project.slot(id)?;
                if target.param == "slot_mix" {
                    return Some((ParamRef::SlotMix(t, s), slot.mix));
                }
                device_param(&slot.device, &|index| ParamRef::Slot(t, s, index))
            }
        }
    }

    fn device_spec(&self, device_: &Device, owner: PluginOwner, param: &str) -> Option<ParamSpec> {
        match device_ {
            Device::BuiltIn { kind, .. } => {
                let kind = device(kind)?;
                Some(kind.params[kind.param(param)?])
            }
            Device::Plugin(_) => {
                let index: usize = param.parse().ok()?;
                let info = self.plugins.get(owner)?.params.iter().find(|p| p.index == index)?;
                let scale = if info.is_toggle { Scale::Toggle } else { Scale::Linear };
                let max = if info.max > info.min { info.max } else { info.min + 1.0 };
                Some(ParamSpec::new("", "", (info.min, max), info.default, "", scale))
            }
            Device::Patch(patch) => {
                let (part, param) = split_param(param)?;
                if let Some(spec) = PART.iter().find(|s| s.id == param) {
                    return Some(*spec);
                }
                self.device_spec(&patch.part(part)?.device, owner.with_part(part), param)
            }
        }
    }

    fn spec(&self, project: &Project, target: &ParamTarget) -> Option<ParamSpec> {
        let mix = |param: &str| {
            let (range, default) = match param {
                "pan" => ((-1.0, 1.0), 0.0),
                "width" => ((0.0, 2.0), 1.0),
                "slot_mix" => ((0.0, 1.0), 1.0),
                _ => ((0.0, 1.25), 1.0),
            };
            ParamSpec::linear("", "", range, default, "")
        };
        let of = |device_: &Device, owner: PluginOwner| self.device_spec(device_, owner, &target.param);
        match target.owner {
            ParamOwner::Project | ParamOwner::Clip(_) | ParamOwner::Modulator(_) => None,
            ParamOwner::Channel(id) => of(&project.channel(id)?.device, PluginOwner::Channel(id)),
            ParamOwner::Slot(id) if target.param != "slot_mix" => of(&project.slot(id)?.device, PluginOwner::Slot(id)),
            _ => Some(mix(&target.param)),
        }
    }

    pub fn focus(&mut self, on: Option<(TrackId, Option<SlotId>)>) {
        if self.focus != on {
            self.focus = on;
            self.send_focus();
        }
    }

    fn send_focus(&mut self) {
        let layout = &self.layout;
        let place = self.focus.and_then(|(track, slot)| match slot {
            Some(slot) => layout.slots.get(&slot).map(|(t, s)| Focus { track: *t, slot: Some(*s) }),
            None => layout.tracks.get(&track).map(|t| Focus { track: *t, slot: None }),
        });
        self.send(Message::Focus(place));
    }

    pub fn sync(&mut self, project: &Arc<Project>, mode: PlayMode, samples: &SampleBank) {
        let plugin_changes = self.plugins.sync(project);
        let frozen = (mode == PlayMode::Song && !self.offline).then(|| project.with_frozen()).flatten().map(Arc::new);
        let project = frozen.as_ref().unwrap_or(project);
        let order = processing_order(project);
        for channel in &project.channels {
            self.channel_meters.entry(channel.id).or_default();
        }
        for track in &project.tracks {
            self.track_meters.entry(track.id).or_default();
        }
        let shape = self.shape(project, &order, samples);
        let params = Self::params(project, &order);
        let rebuilt = self.project.is_none() || shape != self.layout.shape;
        let mut graph = None;
        if rebuilt {
            let mut new = self.build_graph(project, &order, &shape, samples);
            new.params.clone_from(&params);
            if self.project.is_none() {
                let all = new.params.clone();
                all.into_iter().for_each(|(param, value)| new.set(param, value));
                new.snap();
            }
            graph = Some(Box::new(new));
            let number = |i: usize| i as u32;
            self.layout = Layout {
                channels: project.channels.iter().enumerate().map(|(i, c)| (c.id, number(i))).collect(),
                tracks: order.iter().enumerate().map(|(i, t)| (t.id, number(i))).collect(),
                slots: order
                    .iter()
                    .enumerate()
                    .flat_map(|(t, track)| {
                        track.slots.iter().enumerate().map(move |(s, slot)| (slot.id, (number(t), number(s))))
                    })
                    .collect(),
                sends: feeds(&order)
                    .iter()
                    .enumerate()
                    .flat_map(|(to, feeds)| feeds.iter().enumerate().map(move |(i, feed)| (to, i, feed)))
                    .map(|(to, i, feed)| ((order[feed.from].id, order[feed.from].sends[feed.send].to), (number(to), number(i))))
                    .collect(),
                shape,
                params: Vec::new(),
            };
            self.channel_meters.retain(|id, _| self.layout.channels.contains_key(id));
            self.track_meters.retain(|id, _| self.layout.tracks.contains_key(id));
        } else {
            let changed: Vec<_> =
                params.iter().zip(&self.layout.params).filter(|(new, old)| new != old).map(|(new, _)| *new).collect();
            changed.into_iter().for_each(|(param, value)| self.send(Message::Param(param, value)));
        }
        let same_music = self.bank_version == samples.version()
            && self.project.as_ref().is_some_and(|old| same_music(old, project));
        self.bank_version = samples.version();
        let score = (rebuilt || !same_music || self.mode != Some(mode)).then(|| {
            let layout = &self.layout;
            let mut score = compile(
                project,
                mode,
                &Resolver {
                    channels: &layout.channels,
                    track: &|id| layout.tracks.get(&id).copied(),
                    param: &|target| Self::resolve(layout, project, target),
                    spec: &|target| self.spec(project, target),
                    gate: &|id| layout.gate(id),
                    samples,
                },
            );
            if !self.looping {
                score.looped = None;
            }
            Box::new(score)
        });
        if let Some(score) = &score {
            self.tempo = score.tempo.clone();
        }
        self.layout.params = params;
        if graph.is_some() || score.is_some() {
            self.send(Message::Update { graph, score });
        }
        for (owner, index, value) in plugin_changes {
            let index = match (owner.part(), owner.host().device(project)) {
                (None, _) => index as u32,
                (Some(part), Some(Device::Patch(patch))) => match patch.position(part) {
                    Some(at) => device_index(at, index as u32),
                    None => continue,
                },
                _ => continue,
            };
            let param = match owner.host() {
                PluginOwner::Channel(id) => self.layout.channels.get(&id).map(|c| ParamRef::Channel(*c, index)),
                PluginOwner::Slot(id) => self.layout.slots.get(&id).map(|(t, s)| ParamRef::Slot(*t, *s, index)),
                _ => None,
            };
            if let Some(param) = param {
                self.send(Message::Param(param, value));
            }
        }
        self.sync_controls(project);
        self.project = Some(project.clone());
        self.mode = Some(mode);
        if rebuilt {
            self.set_live_channel(self.live_channel);
            self.send_focus();
        }
    }

    fn sync_controls(&mut self, project: &Project) {
        let old = self.project.as_ref().map(|p| p.controls.clone()).unwrap_or_default();
        if old == project.controls {
            return;
        }
        for (links, on) in [(&old, false), (&project.controls, true)] {
            for link in links {
                self.send(Message::Link { channel: link.channel, controller: link.controller, on });
            }
        }
    }

    pub fn touch(&mut self, target: &ParamTarget, on: bool) {
        let Some(project) = &self.project else { return };
        if let Some((param, _)) = Self::resolve(&self.layout, project, target) {
            self.send(Message::Touch(param, on));
        }
    }

    pub fn send(&mut self, message: Message) {
        if self.messages.push(message).is_err() {
            log::warn!("The audio engine is not taking messages");
        }
    }

    pub fn note_on(&mut self, channel: ChannelId, key: u8, velocity: f32) {
        if let Some(&channel) = self.layout.channels.get(&channel) {
            self.send(Message::NoteOn { channel, key, velocity });
        }
    }

    pub fn note_off(&mut self, channel: ChannelId, key: u8) {
        if let Some(&channel) = self.layout.channels.get(&channel) {
            self.send(Message::NoteOff { channel, key });
        }
    }

    pub fn measure(&mut self, slot: SlotId) {
        self.send(Message::Measure(slot.0));
    }

    pub fn choose_program(&mut self, channel: ChannelId, program: u8) {
        if let Some(&channel) = self.layout.channels.get(&channel) {
            self.send(Message::Midi { channel, data: [0xC0, program & 0x7F, 0] });
        }
    }

    pub fn set_live_channel(&mut self, channel: Option<ChannelId>) {
        self.live_channel = channel;
        let index = channel.and_then(|id| self.layout.channels.get(&id).copied());
        self.send(Message::LiveChannel(index));
    }

    pub fn poll(&mut self) -> Heard {
        let mut heard = Heard::default();
        while let Ok(reply) = self.replies.pop() {
            match reply {
                Reply::Live(note) => {
                    let channel = self.layout.shape.channels.get(note.channel as usize);
                    heard.notes.extend(channel.map(|c| (c.id, note)));
                }
                Reply::Control(data) => heard.controls.push(data),
                Reply::Pad(key) => heard.pads.push(key),
                Reply::RoundTrip(id, frames) => heard.round_trips.push((SlotId(id), frames)),
                Reply::Graph(_) | Reply::Score(_) | Reply::Sample(_) => {}
            }
        }
        heard.plugins = self.plugins.poll();
        heard
    }
}

pub const PART: [ParamSpec; 10] = [
    ParamSpec::toggle(PartMix::NAMES[0], "On", true),
    ParamSpec::linear(PartMix::NAMES[1], "Volume", (0.0, 1.25), 1.0, ""),
    ParamSpec::linear(PartMix::NAMES[2], "Pan", (-1.0, 1.0), 0.0, ""),
    ParamSpec::linear(PartMix::NAMES[3], "Mix", (0.0, 1.0), 1.0, ""),
    ParamSpec::integer(PartMix::NAMES[4], "Transpose", (-48.0, 48.0), 0.0, "st"),
    ParamSpec::integer(PartMix::NAMES[5], "Lowest key", (0.0, 127.0), 0.0, ""),
    ParamSpec::integer(PartMix::NAMES[6], "Highest key", (0.0, 127.0), 127.0, ""),
    ParamSpec::integer(PartMix::NAMES[7], "Softest", (0.0, 127.0), 0.0, ""),
    ParamSpec::integer(PartMix::NAMES[8], "Loudest", (0.0, 127.0), 127.0, ""),
    ParamSpec::integer(PartMix::NAMES[9], "Choke group", (0.0, CHOKES), 0.0, ""),
];

fn device_value(device_: &Device, param: &str) -> Option<(u32, f32)> {
    match device_ {
        Device::BuiltIn { kind, params, .. } => {
            let kind = device(kind)?;
            let index = kind.param(param)?;
            Some((index as u32, params.get(param).copied().unwrap_or(kind.params[index].default)))
        }
        Device::Plugin(plugin) => {
            let index: usize = param.parse().ok()?;
            Some((index as u32, plugin.params.iter().find(|p| p.0 == index).map_or(0.0, |p| p.1)))
        }
        Device::Patch(patch) => {
            let (part, param) = split_param(param)?;
            let at = patch.position(part)?;
            let part = &patch.parts[at];
            if let Some(index) = PartMix::NAMES.iter().position(|n| *n == param) {
                return Some((mix_index(at, index), part.mix.value(index)));
            }
            let (index, value) = device_value(&part.device, param)?;
            Some((device_index(at, index), value))
        }
    }
}

fn part_params((at, part): (usize, &zeststepper_model::patch::Part), set: &mut dyn FnMut(u32, f32)) {
    (0..PartMix::NAMES.len()).for_each(|i| set(mix_index(at, i), part.mix.value(i)));
    if let Device::BuiltIn { .. } = part.device {
        every_param(&part.device, &mut |index, value| set(device_index(at, index), value));
    }
}

fn built_in_params(device_: &Device, mut set: impl FnMut(u32, f32)) {
    every_param(device_, &mut set);
}

fn every_param(device_: &Device, set: &mut dyn FnMut(u32, f32)) {
    if let Device::Patch(patch) = device_ {
        patch.parts.iter().enumerate().for_each(|part| part_params(part, set));
        return;
    }
    if let Device::BuiltIn { kind, params, .. } = device_
        && let Some(kind) = device(kind)
    {
        for (index, spec) in kind.params.iter().enumerate() {
            set(index as u32, params.get(spec.id).copied().unwrap_or(spec.default));
        }
    }
}

fn sends_midi(device_: &Device) -> bool {
    match device_ {
        Device::BuiltIn { kind, .. } => kind == "midi",
        Device::Patch(patch) => patch.parts.iter().any(|p| sends_midi(&p.device)),
        _ => false,
    }
}

fn is_still(project: &Project) -> bool {
    project.automations.is_empty() && project.modulators.is_empty() && project.patterns.iter().all(|p| p.moves.is_empty())
}

fn same_music(a: &Arc<Project>, b: &Arc<Project>) -> bool {
    fn same<T>(a: &[Arc<T>], b: &[Arc<T>]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b))
    }
    fn limits(project: &Project) -> impl Iterator<Item = (SlotId, &[PatternId])> {
        project.tracks.iter().flat_map(|t| &t.slots).filter(|s| !s.only_in.is_empty()).map(|s| (s.id, s.only_in.as_slice()))
    }
    Arc::ptr_eq(a, b)
        || (limits(a).eq(limits(b))
            && same(&a.patterns, &b.patterns)
            && same(&a.automations, &b.automations)
            && a.clips == b.clips
            && a.lanes == b.lanes
            && (a.bpm, a.meter, a.swing, a.loop_region) == (b.bpm, b.meter, b.swing, b.loop_region)
            && (&a.meters, &a.modulators, a.crossfade) == (&b.meters, &b.modulators, b.crossfade)
            && a.channels.iter().map(|c| (c.swing, c.arp, c.echo)).eq(b.channels.iter().map(|c| (c.swing, c.arp, c.echo)))
            && (is_still(a) || (a.channels == b.channels && a.tracks == b.tracks)))
}
