use zest_host_ipc::TimeInfo;
use zeststepper_dsp::common::{Smooth, pan_gains};
use zeststepper_dsp::{Context, NoteOn};
use zeststepper_model::patch::{PATCH_IN, PATCH_OUT, PartMix, Patch, Wire};

use crate::graph::{EffectNode, InstrumentNode, SlotNode, Stereo, StereoDelay, stereo};
use crate::plugins::PluginDevice;

const PLACE: u32 = 20;
const MIX: u32 = 0xf_0000;
const EVENTS: usize = 512;

pub fn device_index(part: usize, index: u32) -> u32 {
    (part as u32) << PLACE | index.min(MIX - 1)
}

pub fn mix_index(part: usize, index: usize) -> u32 {
    (part as u32) << PLACE | (MIX + index as u32)
}

pub struct Delays {
    pub arrivals: Vec<usize>,
    pub outputs: Vec<usize>,
    pub total: usize,
}

pub fn delays(patch: &Patch, latencies: &[usize]) -> Delays {
    let mut arrivals = vec![0; patch.parts.len()];
    let mut outputs = vec![0; patch.parts.len()];
    let latest = |id: u32, outputs: &[usize]| {
        let from = |w: &Wire| patch.position(w.from).map_or(0, |i| outputs[i]);
        patch.wires.iter().filter(|w| w.to == id).map(from).max().unwrap_or(0)
    };
    for index in patch.order() {
        arrivals[index] = latest(patch.parts[index].id, &outputs);
        outputs[index] = arrivals[index] + latencies[index];
    }
    let total = latest(PATCH_OUT, &outputs);
    Delays { arrivals, outputs, total }
}

struct Feed {
    from: Option<usize>,
    delay: StereoDelay,
}

pub enum PartDevice {
    Plays(InstrumentNode),
    Changes(Box<SlotNode>),
}

struct PartNode {
    device: PartDevice,
    mix: PartMix,
    left: Smooth,
    right: Smooth,
    feeds: Vec<Feed>,
    keys: Vec<Feed>,
    buffer: Stereo,
}

#[derive(Clone, Copy)]
enum Play {
    On(NoteOn, u32),
    Off(u32),
    Slide(f32, f32),
    Stop,
}

pub struct PatchNode {
    parts: Vec<PartNode>,
    order: Vec<usize>,
    output: Vec<Feed>,
    events: Vec<(usize, Play)>,
    key: Stereo,
    dry: Stereo,
    sum: Stereo,
    input: Stereo,
}

fn gather(feeds: &mut [Feed], parts: &[PartNode], input: Option<&Stereo>, to: &mut Stereo, frames: usize) {
    let [left, right] = to;
    left[..frames].fill(0.0);
    right[..frames].fill(0.0);
    for feed in feeds {
        let from = match feed.from {
            Some(index) => parts.get(index).map(|p| &p.buffer),
            None => input,
        };
        let Some(from) = from else { continue };
        for i in 0..frames {
            let (l, r) = feed.delay.next(from[0][i], from[1][i]);
            left[i] += l;
            right[i] += r;
        }
    }
}

impl PartNode {
    fn takes_note(&self, note: &NoteOn) -> bool {
        let (soft, loud, velocity) = (self.mix.soft, self.mix.loud, (note.velocity * 127.0).round().clamp(0.0, 127.0));
        self.takes(note.key) && velocity >= soft.min(loud) && velocity <= soft.max(loud)
    }

    fn choke(&self) -> u32 {
        let group = self.mix.choke as u32;
        if group > 0 { 1 << (group - 1) } else { 0 }
    }

    fn takes(&self, key: f32) -> bool {
        self.mix.on && key >= self.mix.low.min(self.mix.high) && key <= self.mix.low.max(self.mix.high)
    }

    fn level(&mut self) {
        let is_muted = matches!(self.device, PartDevice::Plays(_)) && !self.mix.on;
        let gain = if is_muted { 0.0 } else { self.mix.level * self.mix.level };
        let (left, right) = pan_gains(self.mix.pan);
        self.left.set(gain * left);
        self.right.set(gain * right);
    }

    fn apply(&mut self, frames: usize) {
        let [left, right] = &mut self.buffer;
        for (l, r) in left[..frames].iter_mut().zip(&mut right[..frames]) {
            *l *= self.left.next();
            *r *= self.right.next();
        }
    }

    fn play(&mut self, play: Play, at: usize) {
        let shift = self.mix.keys;
        let play = match play {
            Play::On(note, chokes) if !self.takes_note(&note) => {
                if self.choke() & chokes == 0 {
                    return;
                }
                Play::Stop
            }
            play => play,
        };
        match play {
            Play::Slide(key, _) if !self.takes(key) => {}
            _ => {
                let PartDevice::Plays(device) = &mut self.device else { return };
                match play {
                    Play::On(note, _) => device.note_on(NoteOn { key: note.key + shift, ..note }, at),
                    Play::Off(id) => device.note_off(id, at),
                    Play::Slide(key, frames) => device.slide(key + shift, frames, at),
                    Play::Stop => device.stop(at),
                }
            }
        }
    }

    fn render(&mut self, from: usize, to: usize, context: &Context) {
        if let PartDevice::Plays(InstrumentNode::BuiltIn(device)) = &mut self.device
            && to > from
        {
            let [left, right] = &mut self.buffer;
            device.render(&mut left[from..to], &mut right[from..to], context);
        }
    }

    fn is_plugin(&self) -> bool {
        matches!(self.device, PartDevice::Plays(InstrumentNode::Plugin(_)))
    }
}

impl PatchNode {
    pub fn new(patch: &Patch, devices: Vec<PartDevice>, latencies: &[usize], rate: f32) -> Self {
        let delays = delays(patch, latencies);
        let feeds = |to: u32, key: bool, arrival: usize| -> Vec<Feed> {
            let feed = |wire: &Wire| {
                let from = patch.position(wire.from);
                (from.is_some() || wire.from == PATCH_IN).then(|| {
                    let output = from.map_or(0, |i| delays.outputs[i]);
                    Feed { from, delay: StereoDelay::new(arrival - output) }
                })
            };
            patch.wires.iter().filter(|w| w.to == to && w.key == key).filter_map(feed).collect()
        };
        let parts = patch.parts.iter().zip(devices).enumerate().map(|(i, (part, device))| {
            let mut node = PartNode {
                device,
                mix: part.mix,
                left: Smooth::new(0.0, rate),
                right: Smooth::new(0.0, rate),
                feeds: feeds(part.id, false, delays.arrivals[i]),
                keys: feeds(part.id, true, delays.arrivals[i]),
                buffer: stereo(),
            };
            node.level();
            node.left.snap();
            node.right.snap();
            node
        });
        Self {
            parts: parts.collect(),
            order: patch.order(),
            output: feeds(PATCH_OUT, false, delays.total),
            events: Vec::with_capacity(EVENTS),
            key: stereo(),
            dry: stereo(),
            sum: stereo(),
            input: stereo(),
        }
    }

    pub fn set_param(&mut self, index: usize, value: f32) {
        let index = index as u32;
        let Some(part) = self.parts.get_mut((index >> PLACE) as usize) else { return };
        let inner = index & ((1 << PLACE) - 1);
        if inner >= MIX {
            part.mix.set((inner - MIX) as usize, value);
            part.level();
            if let PartDevice::Changes(slot) = &mut part.device {
                slot.mix.set(if part.mix.on { part.mix.mix } else { 0.0 });
            }
            return;
        }
        match &mut part.device {
            PartDevice::Plays(device) => device.set_param(inner as usize, value),
            PartDevice::Changes(slot) => slot.device.set_param(inner as usize, value),
        }
    }

    pub fn plugin(&mut self, index: u32) -> Option<(&mut PluginDevice, usize)> {
        let inner = index & ((1 << PLACE) - 1);
        match &mut self.parts.get_mut((index >> PLACE) as usize)?.device {
            PartDevice::Plays(InstrumentNode::Plugin(plugin)) if inner < MIX => Some((plugin, inner as usize)),
            PartDevice::Changes(slot) if inner < MIX => match &mut slot.device {
                EffectNode::Plugin(plugin) => Some((plugin, inner as usize)),
                _ => None,
            },
            _ => None,
        }
    }

    fn push(&mut self, at: usize, play: Play) {
        self.parts.iter_mut().filter(|p| p.is_plugin()).for_each(|p| p.play(play, at));
        if self.events.len() == self.events.capacity() {
            return;
        }
        let mut place = self.events.len();
        while place > 0 && self.events[place - 1].0 > at {
            place -= 1;
        }
        self.events.insert(place, (at, play));
    }

    pub fn note_on(&mut self, note: NoteOn, at: usize) {
        let takers = self.parts.iter().filter(|p| p.takes_note(&note));
        let chokes = takers.fold(0, |all, part| all | part.choke());
        self.push(at, Play::On(note, chokes));
    }

    pub fn note_off(&mut self, id: u32, at: usize) {
        self.push(at, Play::Off(id));
    }

    pub fn slide(&mut self, key: f32, frames: f32, at: usize) {
        self.push(at, Play::Slide(key, frames));
    }

    pub fn stop(&mut self, at: usize) {
        self.push(at, Play::Stop);
    }

    pub fn midi(&mut self, at: usize, data: &[u8]) {
        for part in &mut self.parts {
            match &mut part.device {
                PartDevice::Plays(InstrumentNode::Plugin(plugin)) => plugin.midi(at, data),
                PartDevice::Plays(InstrumentNode::BuiltIn(device)) if data.len() == 3 => device.midi([data[0], data[1], data[2]]),
                _ => {}
            }
        }
    }

    pub fn take_midi(&mut self, to: &mut dyn FnMut(zeststepper_dsp::MidiEvent)) {
        for part in &mut self.parts {
            if let PartDevice::Plays(InstrumentNode::BuiltIn(device)) = &mut part.device {
                device.take_midi(to);
            }
        }
    }

    pub fn close_midi(&mut self, to: &mut dyn FnMut(zeststepper_dsp::MidiEvent)) {
        for part in &mut self.parts {
            if let PartDevice::Plays(InstrumentNode::BuiltIn(device)) = &mut part.device {
                device.reset();
            }
        }
        self.take_midi(to);
    }

    pub fn begin(&mut self, frames: usize, time: &TimeInfo) {
        for part in &mut self.parts {
            if let PartDevice::Plays(InstrumentNode::Plugin(plugin)) = &mut part.device {
                plugin.begin(frames, time, &[]);
            }
        }
    }

    fn render(&mut self, frames: usize, context: &Context) {
        for part in self.parts.iter_mut().filter(|p| matches!(p.device, PartDevice::Plays(_))) {
            part.buffer.iter_mut().for_each(|side| side[..frames].fill(0.0));
            if let PartDevice::Plays(InstrumentNode::Plugin(plugin)) = &mut part.device {
                let [left, right] = &mut part.buffer;
                let (left, right) = (&mut left[..frames], &mut right[..frames]);
                if !plugin.finish(left, right, &mut [], false) {
                    left.fill(0.0);
                    right.fill(0.0);
                }
            } else {
                let mut done = 0;
                for &(at, play) in &self.events {
                    let at = at.min(frames - 1).max(done);
                    part.render(done, at, context);
                    done = at;
                    part.play(play, at);
                }
                part.render(done, frames, context);
            }
            part.apply(frames);
        }
        self.events.clear();
    }

    pub fn change(&mut self, sides: [&mut [f32]; 2], context: &Context, time: &TimeInfo) {
        let mut input = std::mem::take(&mut self.input);
        for (to, from) in input.iter_mut().zip(&sides) {
            to[..from.len()].copy_from_slice(from);
        }
        self.process(sides, Some(&input), context, time);
        self.input = input;
    }

    pub fn process(&mut self, sides: [&mut [f32]; 2], input: Option<&Stereo>, context: &Context, time: &TimeInfo) {
        let frames = sides[0].len();
        self.render(frames, context);
        for number in 0..self.order.len() {
            let index = self.order[number];
            if matches!(self.parts[index].device, PartDevice::Plays(_)) {
                continue;
            }
            let mut feeds = std::mem::take(&mut self.parts[index].feeds);
            let mut keys = std::mem::take(&mut self.parts[index].keys);
            gather(&mut feeds, &self.parts, input, &mut self.sum, frames);
            if !keys.is_empty() {
                gather(&mut keys, &self.parts, input, &mut self.key, frames);
            }
            let part = &mut self.parts[index];
            for (to, from) in part.buffer.iter_mut().zip(&self.sum) {
                to[..frames].copy_from_slice(&from[..frames]);
            }
            let key = (!keys.is_empty()).then_some(&self.key);
            if let PartDevice::Changes(slot) = &mut part.device {
                slot.process(&mut part.buffer, key, &mut self.dry, 0..frames, context, time);
            }
            (part.feeds, part.keys) = (feeds, keys);
            part.apply(frames);
        }
        gather(&mut self.output, &self.parts, input, &mut self.sum, frames);
        for (to, from) in sides.into_iter().zip(&self.sum) {
            to.copy_from_slice(&from[..frames]);
        }
    }
}

impl EffectNode {
    pub fn set_param(&mut self, index: usize, value: f32) {
        match self {
            Self::Pass => {}
            Self::Insert(insert) => insert.set_param(index, value),
            Self::BuiltIn(device) => device.set_param(index, value),
            Self::Plugin(plugin) => plugin.set_param(index, value),
            Self::Patch(patch) => patch.set_param(index, value),
        }
    }
}
