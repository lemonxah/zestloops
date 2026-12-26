use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use zest_host_ipc::{
    AudioLink, BRIGHTNESS, Command, Event, MAX_CHANNELS, MAX_EVENTS, MidiMessage, PANNING, ParamChange, ParamInfo, PluginKey, PluginProcess, TUNING, TimeInfo,
};
use zeststepper_dsp::NoteOn;
use zeststepper_model::{Channel, ChannelId, Device, PluginRef, Project, SlotId};

use crate::graph::OutNode;
use crate::shared::AtomicF32;

const LIVE_WAIT: Duration = Duration::from_millis(10);
const OFFLINE_WAIT: Duration = Duration::from_secs(30);
const NOTES: usize = 128;
const GLIDE: usize = 64;
const ROUNDING: f32 = 0.55;
const SILENCE: [f32; crate::BLOCK] = [0.0; crate::BLOCK];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluginOwner {
    Channel(ChannelId),
    Slot(SlotId),
    ChannelPart(ChannelId, u32),
    SlotPart(SlotId, u32),
}

impl PluginOwner {
    pub fn with_part(self, part: u32) -> Self {
        match self {
            Self::Channel(id) | Self::ChannelPart(id, _) => Self::ChannelPart(id, part),
            Self::Slot(id) | Self::SlotPart(id, _) => Self::SlotPart(id, part),
        }
    }

    pub fn host(self) -> Self {
        match self {
            Self::Channel(id) | Self::ChannelPart(id, _) => Self::Channel(id),
            Self::Slot(id) | Self::SlotPart(id, _) => Self::Slot(id),
        }
    }

    pub fn part(self) -> Option<u32> {
        match self {
            Self::ChannelPart(_, part) | Self::SlotPart(_, part) => Some(part),
            _ => None,
        }
    }

    pub fn device(self, project: &Project) -> Option<&Device> {
        let device = match self {
            Self::Channel(id) | Self::ChannelPart(id, _) => &project.channel(id)?.device,
            Self::Slot(id) | Self::SlotPart(id, _) => &project.slot(id)?.device,
        };
        match (self.part(), device) {
            (None, device) => Some(device),
            (Some(part), Device::Patch(patch)) => patch.part(part).map(|p| &p.device),
            _ => None,
        }
    }

    pub fn device_mut(self, project: &mut Project) -> Option<&mut Device> {
        let device = match self {
            Self::Channel(id) | Self::ChannelPart(id, _) => &mut project.channel_mut(id)?.device,
            Self::Slot(id) | Self::SlotPart(id, _) => &mut project.slot_mut(id)?.device,
        };
        match (self.part(), device) {
            (None, device) => Some(device),
            (Some(part), Device::Patch(patch)) => patch.part_mut(part).map(|p| &mut p.device),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginStatus {
    Loading,
    Ready,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PluginNotice {
    Changed(PluginOwner),
    Parameter { owner: PluginOwner, index: usize, value: f32 },
    State { owner: PluginOwner, state: Option<String>, params: Vec<(usize, f32)> },
    Failed { owner: PluginOwner, name: String, message: String },
    Window { owner: PluginOwner, open: bool },
}

pub struct PluginDevice {
    link: AudioLink,
    midi: Vec<MidiMessage>,
    params: Vec<ParamChange>,
    notes: Vec<Held>,
    tempo: Option<Tempo>,
    wait: Duration,
    rate: f32,
    load: Arc<AtomicF32>,
}

struct Tempo {
    knob: TempoKnob,
    sent: f32,
    lead: Arc<Lead>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoKnob {
    pub index: usize,
    range: (f32, f32),
    bpm: (f32, f32),
}

impl TempoKnob {
    fn of(info: &ParamInfo) -> Option<Self> {
        if !["tempo", "bpm"].iter().any(|n| info.name.trim().eq_ignore_ascii_case(n)) {
            return None;
        }
        let bpm = match &info.scale {
            Some([least, middle, most]) => {
                let (least, middle, most) = (number(least)?, number(middle)?, number(most)?);
                let is_even = (middle - (least + most) * 0.5).abs() < (most - least) * 0.01;
                (least, most, is_even)
            }
            None => (info.min, info.max, true),
        };
        let fits = bpm.2 && (1.0..=60.0).contains(&bpm.0) && bpm.1 >= 180.0 && info.max > info.min;
        fits.then_some(Self { index: info.index, range: (info.min, info.max), bpm: (bpm.0, bpm.1) })
    }

    fn step(&self) -> f32 {
        (self.range.1 - self.range.0) / (self.bpm.1 - self.bpm.0)
    }

    fn at(&self, bpm: f32) -> f32 {
        self.range.0 + (bpm.clamp(self.bpm.0, self.bpm.1) - self.bpm.0) * self.step()
    }
}

fn number(text: &str) -> Option<f32> {
    let end = text.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).unwrap_or(text.len());
    text[..end].parse().ok()
}

#[derive(Default)]
struct Lead {
    sent: AtomicF32,
    is_lost: AtomicBool,
}

#[derive(Clone, Copy)]
struct Held {
    id: u32,
    key: u8,
    tune: f32,
    wanted: f32,
    step: f32,
    release: f32,
}

impl Held {
    fn number(&self) -> i32 {
        (self.id & 0x7fff_ffff) as i32
    }
}

fn put_in_order<T>(list: &mut [T], offset: impl Fn(&T) -> u32) {
    for i in 1..list.len() {
        let mut at = i;
        while at > 0 && offset(&list[at - 1]) > offset(&list[at]) {
            list.swap(at - 1, at);
            at -= 1;
        }
    }
}

impl PluginDevice {
    fn new(link: AudioLink, offline: bool, rate: f32, load: Arc<AtomicF32>, tempo: Option<Tempo>) -> Self {
        Self {
            link,
            tempo,
            rate,
            load,
            midi: Vec::with_capacity(MAX_EVENTS),
            params: Vec::with_capacity(MAX_EVENTS),
            notes: Vec::with_capacity(NOTES),
            wait: if offline { OFFLINE_WAIT } else { LIVE_WAIT },
        }
    }

    fn push(&mut self, offset: usize, bytes: &[u8]) {
        self.put(MidiMessage::new(offset as u32, bytes));
    }

    fn put(&mut self, message: MidiMessage) {
        if self.midi.len() < self.midi.capacity() {
            self.midi.push(message);
        }
    }

    fn end(&mut self, note: Held, offset: usize) {
        let release = (64.0 + note.release * 63.0).round().clamp(1.0, 127.0) as u8;
        self.put(MidiMessage::new(offset as u32, &[0x80, note.key, release]).with_id(note.number()));
    }

    pub fn midi(&mut self, offset: usize, bytes: &[u8]) {
        self.push(offset, bytes);
    }

    pub fn note_on(&mut self, note: NoteOn, offset: usize) {
        let key = note.key.round().clamp(0.0, 127.0) as u8;
        if let Some(at) = self.notes.iter().position(|n| n.key == key) {
            let old = self.notes.swap_remove(at);
            self.end(old, offset);
        }
        if self.notes.len() < self.notes.capacity() {
            let tune = note.key - key as f32;
            let held = Held { id: note.id, key, tune, wanted: tune, step: 0.0, release: note.feel.release };
            self.notes.push(held);
            let velocity = (note.velocity * 127.0).round().clamp(1.0, 127.0) as u8;
            self.put(MidiMessage::new(offset as u32, &[0x90, key, velocity]).with_id(held.number()));
            if tune.abs() > 1e-3 {
                self.put(MidiMessage::expression(offset as u32, TUNING, key, held.number(), tune));
            }
            if note.pan != 0.0 {
                self.put(MidiMessage::expression(offset as u32, PANNING, key, held.number(), note.pan));
            }
            if note.feel.cutoff != 0.0 {
                self.put(MidiMessage::expression(offset as u32, BRIGHTNESS, key, held.number(), note.feel.cutoff));
            }
        }
    }

    pub fn note_off(&mut self, id: u32, offset: usize) {
        if let Some(at) = self.notes.iter().position(|n| n.id == id) {
            let old = self.notes.swap_remove(at);
            self.end(old, offset);
        }
    }

    pub fn slide(&mut self, key: f32, frames: f32) {
        let far = |note: &Held| (note.key as f32 + note.wanted - key).abs();
        if let Some(note) = self.notes.iter_mut().min_by(|a, b| far(a).total_cmp(&far(b))) {
            note.wanted = key - note.key as f32;
            note.step = (note.wanted - note.tune) / frames.max(1.0);
        }
    }

    fn move_notes(&mut self, frames: usize) {
        for index in 0..self.notes.len() {
            for offset in (0..frames).step_by(GLIDE) {
                let note = &mut self.notes[index];
                if note.step == 0.0 {
                    break;
                }
                let by = note.step * GLIDE as f32;
                if (note.wanted - note.tune).abs() <= by.abs() {
                    (note.tune, note.step) = (note.wanted, 0.0);
                } else {
                    note.tune += by;
                }
                let note = *note;
                self.put(MidiMessage::expression(offset as u32, TUNING, note.key, note.number(), note.tune));
            }
        }
    }

    pub fn stop_notes(&mut self, offset: usize) {
        while let Some(note) = self.notes.pop() {
            self.end(note, offset);
        }
        self.push(offset, &[0xb0, 123, 0]);
    }

    pub fn set_param(&mut self, index: usize, value: f32) {
        self.set_param_at(index, value, 0);
    }

    pub fn set_param_at(&mut self, index: usize, value: f32, offset: usize) {
        let (index, offset) = (index as u32, offset as u32);
        if self.tempo.as_ref().is_some_and(|t| t.knob.index == index as usize) {
            return;
        }
        let is_full = self.params.len() == self.params.capacity();
        match self.params.iter_mut().rfind(|p| p.index == index) {
            Some(last) if last.value == value => {}
            Some(last) if last.offset >= offset || is_full => last.value = value,
            _ if is_full => {}
            _ => self.params.push(ParamChange { offset, index, value }),
        }
    }

    fn keep_time(&mut self, bpm: f32) {
        let Some(mut tempo) = self.tempo.take() else { return };
        let value = tempo.knob.at(bpm);
        if value != tempo.sent || tempo.lead.is_lost.swap(false, Relaxed) {
            self.set_param(tempo.knob.index, value);
            tempo.sent = value;
            tempo.lead.sent.store(value);
        }
        self.tempo = Some(tempo);
    }

    pub fn begin(&mut self, frames: usize, time: &TimeInfo, inputs: &[&[f32]]) {
        let inputs = &inputs[..inputs.len().min(self.link.audio_inputs)];
        self.move_notes(frames);
        self.keep_time(time.bpm as f32);
        put_in_order(&mut self.midi, |m| m.offset);
        put_in_order(&mut self.params, |p| p.offset);
        if self.link.begin(frames, time, &self.midi, &self.params, inputs) {
            self.midi.clear();
            self.params.clear();
        } else {
            self.params.iter_mut().for_each(|p| p.offset = 0);
        }
    }

    pub fn finish(&mut self, left: &mut [f32], right: &mut [f32], outs: &mut [OutNode], single: bool) -> bool {
        let frames = left.len();
        let mono = self.link.audio_outputs == 1 || single;
        let count = self.link.audio_outputs.min(MAX_CHANNELS);
        let mut to: [&mut [f32]; MAX_CHANNELS] = std::array::from_fn(|_| Default::default());
        (to[0], to[1]) = (&mut *left, &mut *right);
        if single {
            to[1] = Default::default();
        }
        for out in outs.iter_mut() {
            let [a, b] = &mut out.buffer;
            let place = if single { out.number } else { out.number * 2 };
            if place + 1 < MAX_CHANNELS {
                to[place] = &mut a[..frames];
                if !single {
                    to[place + 1] = &mut b[..frames];
                }
            }
        }
        let done = self.link.finish(&mut to[..count], &mut |_| {}, self.wait);
        for out in outs.iter_mut().filter(|_| single) {
            let [a, b] = &mut out.buffer;
            b[..frames].copy_from_slice(&a[..frames]);
        }
        if done && mono {
            right.copy_from_slice(left);
        }
        if done {
            let now = self.link.busy_ns as f32 * 1e-9 * self.rate / frames.max(1) as f32;
            let old = self.load.load();
            self.load.store(old + (now - old) * 0.02);
        }
        done && count > 0
    }

    pub fn process_effect(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: Option<(&[f32], &[f32])>,
        frames: usize,
        time: &TimeInfo,
    ) -> bool {
        match key {
            Some((a, b)) => self.begin(frames, time, &[left, right, a, b]),
            None => self.begin(frames, time, &[left, right, &SILENCE[..frames], &SILENCE[..frames]]),
        }
        self.finish(left, right, &mut [], false)
    }
}

pub struct Plugin {
    process: Option<PluginProcess>,
    key: PluginKey,
    name: String,
    pub status: PluginStatus,
    pub params: Vec<ParamInfo>,
    pub programs: Vec<(u8, String)>,
    pub window_open: bool,
    window_title: Option<String>,
    turn: u64,
    keeps_time: bool,
    lead: Arc<Lead>,
    known: HashMap<usize, f32>,
    texts: HashMap<usize, String>,
    pub(crate) generation: u64,
    audio: (usize, usize),
    pub(crate) latency: usize,
    rate: f32,
    load: Arc<AtomicF32>,
}

impl Plugin {
    pub fn load(&self) -> f32 {
        self.load.load()
    }

    pub fn value(&self, index: usize) -> Option<f32> {
        self.known.get(&index).copied()
    }

    pub fn outputs(&self) -> usize {
        self.audio.1.min(MAX_CHANNELS)
    }

    pub fn has_mono_outs(&self, channel: &Channel) -> bool {
        channel.mono_outs || self.outputs() % 2 == 1
    }

    pub fn output_groups(&self, channel: &Channel) -> usize {
        if self.has_mono_outs(channel) { self.outputs() } else { self.outputs() / 2 }
    }

    pub fn tempo_knob(&self) -> Option<TempoKnob> {
        self.params.iter().find_map(TempoKnob::of)
    }

    pub fn led(&self) -> Option<TempoKnob> {
        self.tempo_knob().filter(|_| self.keeps_time)
    }

    pub fn text(&self, index: usize) -> Option<&str> {
        self.texts.get(&index).map(String::as_str).filter(|t| !t.is_empty())
    }

    fn is_led(&self, index: usize) -> bool {
        self.led().is_some_and(|p| p.index == index)
    }

    pub(crate) fn device(&self, offline: bool) -> Option<Box<PluginDevice>> {
        let process = self.process.as_ref().filter(|_| self.status == PluginStatus::Ready)?;
        let tempo = self.led().map(|knob| Tempo { knob, sent: f32::NAN, lead: self.lead.clone() });
        let link = process.audio_link(self.audio.0, self.audio.1);
        Some(Box::new(PluginDevice::new(link, offline, self.rate, self.load.clone(), tempo)))
    }
}

pub type Notify = Arc<dyn Fn() + Send + Sync>;

pub struct Plugins {
    program: Option<PathBuf>,
    rate: f32,
    notify: Notify,
    list: HashMap<PluginOwner, Plugin>,
    generation: u64,
    requests: u64,
}

pub fn plugin_refs<'a>(project: &'a Project) -> impl Iterator<Item = (PluginOwner, &'a PluginRef)> {
    let channels = project.channels.iter().map(|c| (PluginOwner::Channel(c.id), &c.device));
    let slots = project.tracks.iter().flat_map(|t| &t.slots).map(|s| (PluginOwner::Slot(s.id), &s.device));
    let parts = |(owner, device): (PluginOwner, &'a Device)| {
        let parts = if let Device::Patch(patch) = device { patch.parts.as_slice() } else { &[] };
        std::iter::once((owner, device)).chain(parts.iter().map(move |p| (owner.with_part(p.id), &p.device)))
    };
    channels.chain(slots).flat_map(parts).filter_map(|(owner, device)| match device {
        Device::Plugin(plugin) => Some((owner, plugin)),
        _ => None,
    })
}

pub fn plugin_mut(project: &mut Project, owner: PluginOwner) -> Option<&mut PluginRef> {
    match owner.device_mut(project)? {
        Device::Plugin(plugin) => Some(plugin),
        _ => None,
    }
}

impl Plugins {
    pub fn new(program: Option<PathBuf>, rate: f32, notify: Notify) -> Self {
        Self { program, rate, notify, list: HashMap::new(), generation: 0, requests: 0 }
    }

    pub fn loads(&self) -> Vec<(PluginOwner, f32)> {
        let mut loads: Vec<_> = self.list.iter().map(|(owner, plugin)| (*owner, plugin.load())).collect();
        loads.sort_by(|a, b| b.1.total_cmp(&a.1));
        loads
    }

    pub fn get(&self, owner: PluginOwner) -> Option<&Plugin> {
        self.list.get(&owner)
    }

    pub fn is_loading(&self) -> bool {
        self.list.values().any(|p| p.status == PluginStatus::Loading)
    }

    pub fn failures(&self) -> Vec<String> {
        let failed = |p: &Plugin| match &p.status {
            PluginStatus::Failed(message) => Some(format!("{}: {message}", p.name)),
            _ => None,
        };
        self.list.values().filter_map(failed).collect()
    }

    fn start(&mut self, plugin: &PluginRef) -> Plugin {
        self.generation += 1;
        let key = PluginKey { format: plugin.format.clone(), uri: plugin.uri.clone() };
        let load = Command::Load {
            key: key.clone(),
            info: serde_json::Value::clone(&plugin.info),
            sample_rate: self.rate as f64,
            state: plugin.state.as_ref().map(|s| s.to_string()),
            params: plugin.params.clone(),
            state_dir: std::env::temp_dir().join(format!("zeststepper-{}", std::process::id())),
        };
        let notify = self.notify.clone();
        let process = match &self.program {
            Some(program) => {
                PluginProcess::start(program, load, move || notify()).map_err(|e| format!("could not start: {e}"))
            }
            None => Err("the plugin host program is not installed".to_string()),
        };
        let (process, status) = match process {
            Ok(process) => (Some(process), PluginStatus::Loading),
            Err(message) => (None, PluginStatus::Failed(message)),
        };
        Plugin {
            process,
            key,
            name: plugin.name.clone(),
            status,
            params: Vec::new(),
            programs: Vec::new(),
            window_open: false,
            window_title: None,
            turn: plugin.turn,
            keeps_time: plugin.keeps_time(),
            lead: Arc::default(),
            known: plugin.params.iter().copied().collect(),
            texts: HashMap::new(),
            generation: self.generation,
            audio: (0, 0),
            latency: 0,
            rate: self.rate,
            load: Arc::default(),
        }
    }

    pub fn sync(&mut self, project: &Project) -> Vec<(PluginOwner, usize, f32)> {
        let wanted: HashMap<PluginOwner, &PluginRef> = plugin_refs(project).collect();
        self.list.retain(|owner, plugin| {
            wanted.get(owner).is_some_and(|w| (&w.format, &w.uri) == (&plugin.key.format, &plugin.key.uri))
        });
        let mut changes = Vec::new();
        for (owner, reference) in wanted {
            match self.list.get_mut(&owner) {
                Some(plugin) if plugin.turn != reference.turn => {
                    let title = plugin.window_title.take().filter(|_| plugin.window_open);
                    self.list.remove(&owner);
                    let plugin = Plugin { window_title: title, ..self.start(reference) };
                    self.list.insert(owner, plugin);
                }
                Some(plugin) => {
                    if plugin.keeps_time != reference.keeps_time() {
                        plugin.keeps_time = !plugin.keeps_time;
                        if plugin.tempo_knob().is_some() {
                            self.generation += 1;
                            plugin.generation = self.generation;
                        }
                    }
                    for &(index, value) in &reference.params {
                        if !plugin.is_led(index) && plugin.known.insert(index, value) != Some(value) {
                            changes.push((owner, index, value));
                        }
                    }
                }
                None => {
                    let plugin = self.start(reference);
                    self.list.insert(owner, plugin);
                }
            }
        }
        changes
    }

    pub fn restart(&mut self, owner: PluginOwner) {
        self.list.remove(&owner);
    }

    pub fn clear(&mut self) {
        self.list.clear();
    }

    pub fn open_window(&mut self, owner: PluginOwner, title: &str) {
        if let Some(plugin) = self.list.get_mut(&owner) {
            plugin.window_title = Some(title.into());
        }
        self.send(owner, Command::OpenUi { title: title.into() });
    }

    pub fn close_window(&self, owner: PluginOwner) {
        self.send(owner, Command::CloseUi);
    }

    pub fn set_offline(&self, offline: bool) {
        self.list.keys().for_each(|owner| self.send(*owner, Command::SetOffline { offline }));
    }

    fn send(&self, owner: PluginOwner, command: Command) {
        if let Some(process) = self.list.get(&owner).and_then(|p| p.process.as_ref()) {
            process.send(command);
        }
    }

    pub fn poll(&mut self) -> Vec<PluginNotice> {
        let mut notices = Vec::new();
        for (&owner, plugin) in &mut self.list {
            while let Some(event) = plugin.process.as_ref().and_then(PluginProcess::try_event) {
                Self::handle(owner, plugin, event, &mut self.generation, &mut notices);
            }
        }
        notices
    }

    fn handle(
        owner: PluginOwner,
        plugin: &mut Plugin,
        event: Event,
        generation: &mut u64,
        notices: &mut Vec<PluginNotice>,
    ) {
        let name = plugin.name.clone();
        let failed = |message: String| PluginNotice::Failed { owner, name: name.clone(), message };
        match event {
            Event::Loaded { audio_inputs, audio_outputs, latency, params, programs, .. } => {
                *generation += 1;
                plugin.generation = *generation;
                plugin.audio = (audio_inputs, audio_outputs);
                plugin.latency = latency as usize;
                plugin.known.extend(params.iter().map(|p| (p.index, p.value)));
                plugin.texts = params.iter().map(|p| (p.index, p.text.clone())).collect();
                plugin.params = params;
                plugin.programs = programs;
                plugin.status = PluginStatus::Ready;
                if let (Some(title), Some(process)) = (plugin.window_title.clone(), &plugin.process) {
                    process.send(Command::OpenUi { title });
                }
                notices.push(PluginNotice::Changed(owner));
            }
            Event::LoadFailed { message } => {
                plugin.status = PluginStatus::Failed(message.clone());
                notices.push(failed(message));
            }
            Event::ParameterChanged { index, value, text } => {
                plugin.texts.insert(index, text);
                let is_new = plugin.known.insert(index, value) != Some(value);
                if let Some(knob) = plugin.led().filter(|k| k.index == index) {
                    let is_lost = (value - plugin.lead.sent.load()).abs() > ROUNDING * knob.step();
                    plugin.lead.is_lost.fetch_or(is_lost, Relaxed);
                } else if is_new {
                    notices.push(PluginNotice::Parameter { owner, index, value });
                }
            }
            Event::State { state, params, .. } => {
                plugin.known.extend(params.iter().copied());
                notices.push(PluginNotice::State { owner, state, params });
            }
            Event::Latency { samples } => {
                plugin.latency = samples as usize;
                notices.push(PluginNotice::Changed(owner));
            }
            Event::UiOpened => {
                plugin.window_open = true;
                notices.push(PluginNotice::Window { owner, open: true });
            }
            Event::UiClosed => {
                plugin.window_open = false;
                notices.push(PluginNotice::Window { owner, open: false });
            }
            Event::UiFailed { message } => notices.push(failed(message)),
            Event::Exited { message } => {
                plugin.window_open = false;
                if !matches!(plugin.status, PluginStatus::Failed(_)) {
                    let message = message.unwrap_or_else(|| "the plugin process ended".into());
                    plugin.status = PluginStatus::Failed(message.clone());
                    notices.push(failed(message));
                }
            }
        }
    }

    pub fn save_states(&mut self, only: Option<PluginOwner>, wait: Duration) -> Vec<PluginNotice> {
        self.requests += 1;
        let request = self.requests;
        let mut waiting: Vec<PluginOwner> = self
            .list
            .iter()
            .filter(|(owner, p)| p.status == PluginStatus::Ready && only.is_none_or(|o| o == **owner || o == owner.host()))
            .map(|(owner, _)| *owner)
            .collect();
        waiting.iter().for_each(|owner| self.send(*owner, Command::SaveState { request }));
        let end = Instant::now() + wait;
        let mut notices = Vec::new();
        while !waiting.is_empty() && Instant::now() < end {
            for notice in self.poll() {
                if let PluginNotice::State { owner, .. } | PluginNotice::Failed { owner, .. } = &notice {
                    waiting.retain(|w| w != owner);
                }
                notices.push(notice);
            }
            if !waiting.is_empty() {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        notices
    }
}

pub fn apply_notice(project: &mut Project, notice: &PluginNotice) {
    match notice {
        PluginNotice::Parameter { owner, index, value } => {
            if let Some(plugin) = plugin_mut(project, *owner) {
                match plugin.params.iter_mut().find(|p| p.0 == *index) {
                    Some(known) => known.1 = *value,
                    None => plugin.params.push((*index, *value)),
                }
            }
        }
        PluginNotice::State { owner, state, params } => {
            if let Some(plugin) = plugin_mut(project, *owner) {
                plugin.state = state.as_deref().map(Into::into);
                plugin.params.clone_from(params);
            }
        }
        _ => {}
    }
}
