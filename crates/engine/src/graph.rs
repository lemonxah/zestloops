use std::marker::PhantomData;
use std::ops::Range;
use std::sync::Arc;

use zeststepper_dsp::common::{DelayLine, Smooth, pan_gains};
use zeststepper_dsp::{Context, Effect, Instrument, MidiEvent, NoteOn};
use zest_host_ipc::TimeInfo;

use crate::BLOCK;
use crate::crew::{Crew, Plan};
use crate::insert::Insert;
use crate::patch::PatchNode;
use crate::plugins::PluginDevice;
use crate::score::AudioClip;
use crate::shared::Meter;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParamRef {
    Channel(u32, u32),
    ChannelMix(u32, MixParam),
    Track(u32, MixParam),
    Slot(u32, u32, u32),
    SlotMix(u32, u32),
    Send(u32, u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MixParam {
    Volume,
    Pan,
    Width,
    Audible,
    Sign,
}

pub type Stereo = [Box<[f32]>; 2];

pub fn stereo() -> Stereo {
    [vec![0.0; BLOCK].into(), vec![0.0; BLOCK].into()]
}

pub const PORT_FRAMES: usize = 8192;

pub struct TrackPorts {
    pub input: Option<Stereo>,
    pub output: Option<Stereo>,
}

impl TrackPorts {
    pub fn new(input: bool, output: bool) -> Option<Box<Self>> {
        let long = |on: bool| on.then(|| [vec![0.0; PORT_FRAMES].into(), vec![0.0; PORT_FRAMES].into()]);
        (input || output).then(|| Box::new(Self { input: long(input), output: long(output) }))
    }
}

pub enum InstrumentNode {
    Silent,
    BuiltIn(Box<dyn Instrument>),
    Plugin(Box<PluginDevice>),
    Patch(Box<PatchNode>),
}

pub enum EffectNode {
    Pass,
    Insert(Box<Insert>),
    BuiltIn(Box<dyn Effect>),
    Plugin(Box<PluginDevice>),
    Patch(Box<PatchNode>),
}

pub enum Origin<T> {
    New(T),
    Kept(usize),
    KeptSlot(usize, usize),
    Moved,
}

#[derive(Debug, Clone)]
pub struct StereoDelay {
    lines: Option<[DelayLine; 2]>,
    frames: usize,
}

impl StereoDelay {
    pub fn new(frames: usize) -> Self {
        let lines = (frames > 0).then(|| [DelayLine::new(frames + 1), DelayLine::new(frames + 1)]);
        Self { lines, frames }
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn next(&mut self, left: f32, right: f32) -> (f32, f32) {
        let Some([a, b]) = &mut self.lines else { return (left, right) };
        a.push(left);
        b.push(right);
        (a.read(self.frames), b.read(self.frames))
    }

    pub fn run(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.frames > 0 {
            for (l, r) in left.iter_mut().zip(right) {
                (*l, *r) = self.next(*l, *r);
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Mix {
    volume: f32,
    pan: f32,
    width: f32,
    audible: f32,
    sign: f32,
    left: Smooth,
    right: Smooth,
    spread: Smooth,
}

impl Mix {
    pub fn new(rate: f32) -> Self {
        let zero = Smooth::new(0.0, rate);
        let one = Smooth::new(1.0, rate);
        Self { volume: 1.0, pan: 0.0, width: 1.0, audible: 1.0, sign: 1.0, left: zero, right: zero, spread: one }
    }

    pub fn set(&mut self, param: MixParam, value: f32) {
        match param {
            MixParam::Volume => self.volume = value.max(0.0),
            MixParam::Pan => self.pan = value,
            MixParam::Width => self.width = value.clamp(0.0, 2.0),
            MixParam::Audible => self.audible = value,
            MixParam::Sign => self.sign = value,
        }
        let (left, right) = pan_gains(self.pan);
        let gain = self.volume * self.volume * self.audible * self.sign;
        self.left.set(gain * left);
        self.right.set(gain * right);
        self.spread.set(self.width);
    }

    pub fn snap(&mut self) {
        self.left.snap();
        self.right.snap();
        self.spread.snap();
    }

    fn is_silent(&self) -> bool {
        self.left.target() == 0.0 && self.right.target() == 0.0 && self.left.is_settled() && self.right.is_settled()
    }

    pub fn apply(&mut self, left: &mut [f32], right: &mut [f32]) {
        let narrow = self.spread.target() != 1.0 || !self.spread.is_settled();
        for (l, r) in left.iter_mut().zip(right) {
            if narrow {
                let spread = self.spread.next();
                let (middle, side) = ((*l + *r) * 0.5, (*l - *r) * 0.5 * spread);
                (*l, *r) = (middle + side, middle - side);
            }
            *l *= self.left.next();
            *r *= self.right.next();
        }
    }
}

pub struct OutNode {
    pub number: usize,
    pub mix: Mix,
    pub delay: StereoDelay,
    pub buffer: Stereo,
}

pub struct ChannelNode {
    pub origin: Origin<()>,
    pub device: InstrumentNode,
    pub track: usize,
    pub cut: u8,
    pub also: Vec<u32>,
    pub mix: Mix,
    pub delay: StereoDelay,
    pub meter: Arc<Meter>,
    pub buffer: Stereo,
    pub outs: Vec<OutNode>,
    pub mono_outs: bool,
    pub rendered: usize,
    pub is_heard: bool,
    pub sends_midi: bool,
}

#[derive(Clone, Copy)]
pub enum Action {
    On(NoteOn),
    Off(u32),
    Slide(f32, f32),
    Raw([u8; 3]),
}

#[derive(Clone, Copy)]
pub struct Timed {
    pub offset: u32,
    pub channel: u32,
    pub action: Action,
}

pub struct Block<'a> {
    pub done: usize,
    pub frames: usize,
    pub rate: f32,
    pub seconds: f64,
    pub context: &'a Context,
    pub time: &'a TimeInfo,
    pub events: &'a [Timed],
    pub audio: &'a [AudioClip],
    pub focus: Option<Focus>,
}

pub struct KeyInput {
    pub track: usize,
    pub delay: StereoDelay,
}

pub struct Gate {
    open: Smooth,
    timing: StereoDelay,
    around: StereoDelay,
    rest: Stereo,
}

impl Gate {
    pub fn new(wait: usize, latency: usize, rate: f32) -> Box<Self> {
        let open = Smooth::new(1.0, rate).with_time(0.0003, rate);
        Box::new(Self { open, timing: StereoDelay::new(wait), around: StereoDelay::new(latency), rest: stereo() })
    }

    fn split(&mut self, left: &mut [f32], right: &mut [f32]) {
        for i in 0..left.len() {
            let level = self.open.next();
            let (open, _) = self.timing.next(level, level);
            let (l, r) = (left[i] * open, right[i] * open);
            (self.rest[0][i], self.rest[1][i]) = self.around.next(left[i] - l, right[i] - r);
            (left[i], right[i]) = (l, r);
        }
    }

    fn join(&self, left: &mut [f32], right: &mut [f32]) {
        left.iter_mut().zip(&self.rest[0]).for_each(|(to, from)| *to += from);
        right.iter_mut().zip(&self.rest[1]).for_each(|(to, from)| *to += from);
    }
}

pub struct SlotNode {
    pub id: u64,
    pub gate: Option<Box<Gate>>,
    pub origin: Origin<()>,
    pub device: EffectNode,
    pub mix: Smooth,
    pub dry_delay: StereoDelay,
    pub key: Option<KeyInput>,
}

pub struct FeedNode {
    pub from: usize,
    pub before: bool,
    pub gain: Smooth,
    pub delay: StereoDelay,
}

pub struct TrackNode {
    pub origin: Origin<()>,
    pub slots: Vec<SlotNode>,
    pub channels: Vec<(usize, Option<usize>)>,
    pub feeds: Vec<FeedNode>,
    pub mix: Mix,
    pub audio_delay: usize,
    pub latency: usize,
    pub id: u64,
    pub ports: Option<Box<TrackPorts>>,
    pub quiet_in: bool,
    pub meter: Arc<Meter>,
    pub buffer: Stereo,
    pub early: Option<Stereo>,
    pub heard: Stereo,
}

#[derive(Default)]
pub struct Graph {
    pub channels: Vec<ChannelNode>,
    pub tracks: Vec<TrackNode>,
    pub params: Vec<(ParamRef, f32)>,
    pub latency: usize,
    pub offline: bool,
    pub cuts: Vec<u8>,
    pub plan: Plan,
}

pub struct Scratch {
    pub dry: Stereo,
    pub key: Stereo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Focus {
    pub track: u32,
    pub slot: Option<u32>,
}

impl Default for Scratch {
    fn default() -> Self {
        Self { dry: stereo(), key: stereo() }
    }
}

fn copy(from: &Stereo, to: &mut Stereo, frames: usize) {
    for (from, to) in from.iter().zip(to) {
        to[..frames].copy_from_slice(&from[..frames]);
    }
}

impl InstrumentNode {
    pub fn set_param(&mut self, index: usize, value: f32) {
        match self {
            Self::Silent => {}
            Self::BuiltIn(device) => device.set_param(index, value),
            Self::Plugin(plugin) => plugin.set_param(index, value),
            Self::Patch(patch) => patch.set_param(index, value),
        }
    }

    pub fn note_on(&mut self, note: NoteOn, offset: usize) {
        match self {
            Self::Silent => {}
            Self::BuiltIn(device) => device.note_on(note),
            Self::Plugin(plugin) => plugin.note_on(note, offset),
            Self::Patch(patch) => patch.note_on(note, offset),
        }
    }

    pub fn note_off(&mut self, id: u32, offset: usize) {
        match self {
            Self::Silent => {}
            Self::BuiltIn(device) => device.note_off(id),
            Self::Plugin(plugin) => plugin.note_off(id, offset),
            Self::Patch(patch) => patch.note_off(id, offset),
        }
    }

    pub fn slide(&mut self, key: f32, frames: f32, offset: usize) {
        match self {
            Self::Silent => {}
            Self::BuiltIn(device) => device.slide(key, frames),
            Self::Plugin(plugin) => plugin.slide(key, frames),
            Self::Patch(patch) => patch.slide(key, frames, offset),
        }
    }

    pub fn stop(&mut self, offset: usize) {
        match self {
            Self::Silent => {}
            Self::BuiltIn(device) => device.reset(),
            Self::Plugin(plugin) => plugin.stop_notes(offset),
            Self::Patch(patch) => patch.stop(offset),
        }
    }
}

impl SlotNode {
    pub fn process(
        &mut self,
        buffer: &mut Stereo,
        key: Option<&Stereo>,
        scratch: &mut Stereo,
        part: Range<usize>,
        context: &Context,
        time: &TimeInfo,
    ) {
        let frames = part.len();
        if let Some(gate) = &mut self.gate {
            let [left, right] = buffer;
            gate.split(&mut left[..frames], &mut right[..frames]);
        }
        self.change(buffer, key, scratch, part, context, time);
        if let Some(gate) = &self.gate {
            let [left, right] = buffer;
            gate.join(&mut left[..frames], &mut right[..frames]);
        }
    }

    fn change(
        &mut self,
        buffer: &mut Stereo,
        key: Option<&Stereo>,
        scratch: &mut Stereo,
        part: Range<usize>,
        context: &Context,
        time: &TimeInfo,
    ) {
        let (at, frames) = (part.start, part.len());
        let [left, right] = buffer;
        let (left, right) = (&mut left[..frames], &mut right[..frames]);
        for i in 0..frames {
            (scratch[0][i], scratch[1][i]) = self.dry_delay.next(left[i], right[i]);
        }
        let idle = self.mix.target() == 0.0 && self.mix.is_settled();
        let key = key.map(|k| (&k[0][..frames], &k[1][..frames]));
        match &mut self.device {
            EffectNode::Pass => {
                left.copy_from_slice(&scratch[0][..frames]);
                right.copy_from_slice(&scratch[1][..frames]);
                return;
            }
            EffectNode::Insert(insert) if idle => insert.rest(at, frames),
            EffectNode::Insert(insert) => insert.process(at, left, right, scratch),
            EffectNode::BuiltIn(_) | EffectNode::Patch(_) if idle => {}
            EffectNode::BuiltIn(device) => device.process(left, right, key, context),
            EffectNode::Patch(patch) => patch.change([left, right], context, time),
            EffectNode::Plugin(plugin) => {
                if !plugin.process_effect(left, right, key, frames, time) {
                    left.copy_from_slice(&scratch[0][..frames]);
                    right.copy_from_slice(&scratch[1][..frames]);
                    return;
                }
            }
        }
        if self.mix.target() == 1.0 && self.mix.is_settled() {
            return;
        }
        for i in 0..frames {
            let mix = if idle { 0.0 } else { self.mix.next() };
            left[i] = scratch[0][i] + (left[i] - scratch[0][i]) * mix;
            right[i] = scratch[1][i] + (right[i] - scratch[1][i]) * mix;
        }
    }
}

struct Cells<'a, T> {
    first: *mut T,
    count: usize,
    list: PhantomData<&'a mut [T]>,
}

unsafe impl<T: Send> Sync for Cells<'_, T> {}

impl<'a, T> Cells<'a, T> {
    fn new(list: &'a mut [T]) -> Self {
        Self { first: list.as_mut_ptr(), count: list.len(), list: PhantomData }
    }

    fn at(&self, index: usize) -> *mut T {
        assert!(index < self.count);
        unsafe { self.first.add(index) }
    }
}

impl ChannelNode {
    pub fn begin(&mut self, index: usize, block: &Block, cuts: &[u8]) {
        self.rendered = 0;
        if !matches!(self.device, InstrumentNode::Plugin(_) | InstrumentNode::Patch(_)) {
            return;
        }
        self.play(index, block, cuts);
        match &mut self.device {
            InstrumentNode::Plugin(plugin) => plugin.begin(block.frames, block.time, &[]),
            InstrumentNode::Patch(patch) => patch.begin(block.frames, block.time),
            _ => {}
        }
    }

    fn play(&mut self, index: usize, block: &Block, cuts: &[u8]) {
        for event in block.events {
            let at = (event.offset as usize).min(block.frames - 1);
            let from = event.channel as usize;
            if from != index {
                if matches!(event.action, Action::On(_)) && self.cut > 0 && cuts.get(from) == Some(&self.cut) {
                    self.catch_up(at, block.context);
                    self.device.stop(at);
                }
                continue;
            }
            self.catch_up(at, block.context);
            match (event.action, &mut self.device) {
                (Action::On(note), device) => device.note_on(note, at),
                (Action::Off(id), device) => device.note_off(id, at),
                (Action::Slide(key, frames), device) => device.slide(key, frames, at),
                (Action::Raw(data), InstrumentNode::Plugin(plugin)) => plugin.midi(at, &data),
                (Action::Raw(data), InstrumentNode::Patch(patch)) => patch.midi(at, &data),
                (Action::Raw(data), InstrumentNode::BuiltIn(device)) => device.midi(data),
                (Action::Raw(_), InstrumentNode::Silent) => {}
            }
        }
    }

    fn catch_up(&mut self, to: usize, context: &Context) {
        let from = self.rendered;
        if let InstrumentNode::BuiltIn(device) = &mut self.device
            && to > from
        {
            let [left, right] = &mut self.buffer;
            left[from..to].fill(0.0);
            right[from..to].fill(0.0);
            device.render(&mut left[from..to], &mut right[from..to], context);
        }
        self.rendered = to.max(from);
    }

    fn render(&mut self, index: usize, block: &Block, cuts: &[u8]) {
        let frames = block.frames;
        if matches!(self.device, InstrumentNode::BuiltIn(_)) {
            self.play(index, block, cuts);
            self.catch_up(frames, block.context);
        }
        let [left, right] = &mut self.buffer;
        let (left, right) = (&mut left[..frames], &mut right[..frames]);
        match &mut self.device {
            InstrumentNode::Silent => {
                left.fill(0.0);
                right.fill(0.0);
            }
            InstrumentNode::BuiltIn(_) => {}
            InstrumentNode::Plugin(plugin) => {
                if !plugin.finish(left, right, &mut self.outs, self.mono_outs) {
                    left.fill(0.0);
                    right.fill(0.0);
                    self.outs.iter_mut().flat_map(|o| &mut o.buffer).for_each(|side| side[..frames].fill(0.0));
                }
            }
            InstrumentNode::Patch(patch) => {
                left.fill(0.0);
                right.fill(0.0);
                patch.process([left, right], None, block.context, block.time);
            }
        }
        let is_delayed = self.delay.frames() > 0 || self.outs.iter().any(|o| o.delay.frames() > 0);
        self.is_heard = !self.mix.is_silent() || is_delayed;
        if !self.is_heard {
            return;
        }
        self.mix.apply(left, right);
        self.meter.add(left, right);
        self.delay.run(left, right);
        for out in &mut self.outs {
            let [left, right] = &mut out.buffer;
            let (left, right) = (&mut left[..frames], &mut right[..frames]);
            out.mix.apply(left, right);
            self.meter.add(left, right);
            out.delay.run(left, right);
        }
    }
}

fn add(from: &Stereo, to: &mut Stereo, frames: usize) {
    for (from, to) in from.iter().zip(to) {
        to[..frames].iter_mut().zip(&from[..frames]).for_each(|(to, from)| *to += from);
    }
}

impl TrackNode {
    unsafe fn process(index: usize, block: &Block, channels: &Cells<ChannelNode>, tracks: &Cells<TrackNode>, scratch: &mut Scratch) {
        let track = unsafe { &mut *tracks.at(index) };
        let frames = block.frames;
        track.buffer.iter_mut().for_each(|side| side[..frames].fill(0.0));
        for (channel, out) in &track.channels {
            let channel = channels.at(*channel);
            if unsafe { (*channel).is_heard } {
                let outs = unsafe { &(*channel).outs };
                let from = out.and_then(|out| outs.get(out)).map(|o| &o.buffer);
                add(from.unwrap_or(unsafe { &(*channel).buffer }), &mut track.buffer, frames);
            }
        }
        track.play_audio(index, block);
        for feed in &mut track.feeds {
            let from = tracks.at(feed.from);
            let early = if feed.before { unsafe { &(*from).early }.as_ref() } else { None };
            let from = early.unwrap_or(unsafe { &(*from).buffer });
            let [left, right] = &mut track.buffer;
            for i in 0..frames {
                let (l, r) = feed.delay.next(from[0][i], from[1][i]);
                let gain = feed.gain.next();
                left[i] += l * gain;
                right[i] += r * gain;
            }
        }
        let focus = block.focus.filter(|f| f.track as usize == index);
        let place = block.done..block.done + frames;
        if let Some(input) = track.ports.as_ref().and_then(|p| p.input.as_ref()).filter(|_| !track.quiet_in) {
            for (to, from) in track.buffer.iter_mut().zip(input) {
                let from = from.get(place.clone()).unwrap_or_default();
                to.iter_mut().zip(from).for_each(|(to, from)| *to += from);
            }
        }
        for (number, slot) in track.slots.iter_mut().enumerate() {
            let key = slot.key.as_mut().map(|key| {
                let from = unsafe { &(*tracks.at(key.track)).buffer };
                let [left, right] = &mut scratch.key;
                for i in 0..frames {
                    (left[i], right[i]) = key.delay.next(from[0][i], from[1][i]);
                }
            });
            let key = key.map(|()| &scratch.key);
            slot.process(&mut track.buffer, key, &mut scratch.dry, block.done..block.done + frames, block.context, block.time);
            if focus.is_some_and(|f| f.slot == Some(number as u32)) {
                copy(&track.buffer, &mut track.heard, frames);
            }
        }
        if let Some(early) = &mut track.early {
            match track.mix.audible == 0.0 {
                true => early.iter_mut().for_each(|side| side[..frames].fill(0.0)),
                false => copy(&track.buffer, early, frames),
            }
        }
        let [left, right] = &mut track.buffer;
        let (left, right) = (&mut left[..frames], &mut right[..frames]);
        track.mix.apply(left, right);
        track.meter.add(left, right);
        if let Some([to_left, to_right]) = track.ports.as_mut().and_then(|p| p.output.as_mut())
            && let (Some(l), Some(r)) = (to_left.get_mut(place.clone()), to_right.get_mut(place))
        {
            l.copy_from_slice(left);
            r.copy_from_slice(right);
        }
        if focus.is_some_and(|f| f.slot.is_none()) {
            copy(&track.buffer, &mut track.heard, frames);
        }
    }

    fn play_audio(&mut self, index: usize, block: &Block) {
        let first = block.audio.partition_point(|c| (c.track as usize) < index);
        let rate = block.rate as f64;
        let now = block.seconds - self.audio_delay as f64 / rate;
        let [left, right] = &mut self.buffer;
        for clip in block.audio[first..].iter().take_while(|c| c.track as usize == index) {
            let (start, end) = clip.seconds;
            if now >= end || now + block.frames as f64 / rate <= start {
                continue;
            }
            for i in 0..block.frames {
                let at = now + i as f64 / rate;
                if at < start || at >= end {
                    continue;
                }
                let (l, r) = clip.at(at, rate);
                left[i] += l;
                right[i] += r;
            }
        }
    }
}

impl Graph {
    pub fn set(&mut self, param: ParamRef, value: f32) {
        if !value.is_finite() {
            return;
        }
        match param {
            ParamRef::Channel(c, index) => {
                if let Some(channel) = self.channels.get_mut(c as usize) {
                    channel.device.set_param(index as usize, value);
                }
            }
            ParamRef::ChannelMix(c, param) => {
                if let Some(channel) = self.channels.get_mut(c as usize) {
                    channel.mix.set(param, value);
                    channel.outs.iter_mut().for_each(|o| o.mix.set(param, value));
                }
            }
            ParamRef::Track(t, param) => {
                if let Some(track) = self.tracks.get_mut(t as usize) {
                    track.mix.set(param, value);
                }
            }
            ParamRef::Slot(t, s, index) => {
                if let Some(slot) = self.slot(t, s) {
                    slot.device.set_param(index as usize, value);
                }
            }
            ParamRef::SlotMix(t, s) => {
                if let Some(slot) = self.slot(t, s) {
                    slot.mix.set(value.clamp(0.0, 1.0));
                }
            }
            ParamRef::Send(t, s) => {
                if let Some(send) = self.tracks.get_mut(t as usize).and_then(|t| t.feeds.get_mut(s as usize)) {
                    send.gain.set(value * value);
                }
            }
        }
    }

    pub fn open(&mut self, (track, slot): (u32, u32), on: bool, at_once: bool) {
        if let Some(gate) = self.slot(track, slot).and_then(|s| s.gate.as_mut()) {
            gate.open.set(on as u32 as f32);
            if at_once {
                gate.open.snap();
            }
        }
    }

    pub fn plugin(&mut self, param: ParamRef) -> Option<(&mut PluginDevice, usize)> {
        match param {
            ParamRef::Channel(c, index) => match &mut self.channels.get_mut(c as usize)?.device {
                InstrumentNode::Plugin(plugin) => Some((plugin, index as usize)),
                InstrumentNode::Patch(patch) => patch.plugin(index),
                _ => None,
            },
            ParamRef::Slot(t, s, index) => match &mut self.slot(t, s)?.device {
                EffectNode::Plugin(plugin) => Some((plugin, index as usize)),
                EffectNode::Patch(patch) => patch.plugin(index),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn insert(&mut self, id: u64) -> Option<&mut Insert> {
        let slot = self.tracks.iter_mut().flat_map(|t| &mut t.slots).find(|s| s.id == id)?;
        match &mut slot.device {
            EffectNode::Insert(insert) => Some(insert),
            _ => None,
        }
    }

    fn slot(&mut self, track: u32, slot: u32) -> Option<&mut SlotNode> {
        self.tracks.get_mut(track as usize)?.slots.get_mut(slot as usize)
    }

    pub fn take_devices(&mut self, old: &mut Graph) {
        for channel in &mut self.channels {
            if let Origin::Kept(index) = channel.origin
                && let Some(from) = old.channels.get_mut(index)
            {
                std::mem::swap(&mut channel.device, &mut from.device);
                channel.mix = from.mix;
                channel.outs.iter_mut().for_each(|o| o.mix = from.mix);
            }
            channel.origin = Origin::Moved;
        }
        for track in &mut self.tracks {
            if let Origin::Kept(index) = track.origin
                && let Some(from) = old.tracks.get_mut(index)
            {
                track.mix = from.mix;
                if let (Some(new), Some(old)) = (&mut track.ports, &mut from.ports)
                    && new.input.is_some() == old.input.is_some()
                    && new.output.is_some() == old.output.is_some()
                {
                    std::mem::swap(new, old);
                }
            }
            track.origin = Origin::Moved;
            for slot in &mut track.slots {
                if let Origin::KeptSlot(t, s) = slot.origin
                    && let Some(from) = old.tracks.get_mut(t).and_then(|t| t.slots.get_mut(s))
                {
                    std::mem::swap(&mut slot.device, &mut from.device);
                    slot.mix = from.mix;
                    if let (Some(gate), Some(from)) = (&mut slot.gate, &from.gate) {
                        gate.open = from.open;
                    }
                }
                slot.origin = Origin::Moved;
            }
        }
        for i in 0..self.params.len() {
            let (param, value) = self.params[i];
            self.set(param, value);
        }
    }

    pub fn snap(&mut self) {
        for channel in &mut self.channels {
            channel.mix.snap();
            channel.outs.iter_mut().for_each(|o| o.mix.snap());
        }
        for track in &mut self.tracks {
            track.mix.snap();
            track.slots.iter_mut().for_each(|s| s.mix.snap());
            track.feeds.iter_mut().for_each(|s| s.gain.snap());
        }
    }

    pub fn take_midi(&mut self, to: &mut dyn FnMut(MidiEvent)) {
        for channel in &mut self.channels {
            match &mut channel.device {
                InstrumentNode::BuiltIn(device) => device.take_midi(to),
                InstrumentNode::Patch(patch) => patch.take_midi(to),
                _ => {}
            }
        }
    }

    pub fn close_midi(&mut self, to: &mut dyn FnMut(MidiEvent)) {
        for channel in self.channels.iter_mut().filter(|c| c.sends_midi) {
            match &mut channel.device {
                InstrumentNode::BuiltIn(device) => {
                    device.reset();
                    device.take_midi(to);
                }
                InstrumentNode::Patch(patch) => patch.close_midi(to),
                _ => {}
            }
        }
    }

    pub fn render(&mut self, crew: &Crew, with_help: bool, block: &Block, scratch: &mut [Scratch]) {
        let Self { channels, tracks, cuts, plan, .. } = self;
        for (index, channel) in channels.iter_mut().enumerate() {
            channel.begin(index, block, cuts);
        }
        let count = channels.len();
        let (channels, tracks, scratch) = (Cells::new(channels), Cells::new(tracks), Cells::new(scratch));
        crew.run(plan, with_help, &|task, who| unsafe {
            match task.checked_sub(count) {
                None => (*channels.at(task)).render(task, block, cuts),
                Some(index) => TrackNode::process(index, block, &channels, &tracks, &mut *scratch.at(who)),
            }
        });
    }

    pub fn output(&self) -> Option<&Stereo> {
        self.tracks.last().map(|t| &t.buffer)
    }
}
