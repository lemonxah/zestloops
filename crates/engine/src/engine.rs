use std::f32::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

use rtrb::{Consumer, Producer};
use zest_host_ipc::TimeInfo;
use zeststepper_dsp::common::{decay_factor, flush_denormals, wrap};
use zeststepper_dsp::{Context, NoteOn, Sample};
use zeststepper_model::play::pick;
use zeststepper_model::{NoteValue, Order, TICKS_PER_QUARTER};

use crate::BLOCK;
use crate::crew::{Crew, MOST_HELPERS};
use crate::graph::{Action, Block, Focus, Graph, Origin, ParamRef, Scratch, Timed};
use crate::score::{LEAD, ModSource, Score};
use crate::shared::Shared;

const ACTIVE: usize = 2048;
const EVENTS: usize = 4096;
const TOUCHED: usize = 32;
const SENT: usize = 1024;
const LATER: usize = 1024;
const PRESSED: usize = 64;
pub const TAP: usize = 32_768;
pub const WORTH_SHARING: f32 = 0.1;
const CLOSE: f64 = 1e-6;
const PART: usize = 64;
const EARLY: f64 = 240.0;
const PEDAL: u8 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MidiIn {
    pub offset: u32,
    pub data: [u8; 3],
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Start {
    #[default]
    Now,
    AfterOneBar,
    FirstNote,
}

pub enum Message {
    Update { graph: Option<Box<Graph>>, score: Option<Box<Score>> },
    Param(ParamRef, f32),
    Play(Start),
    Stop,
    Seek(f64),
    Record(bool),
    Metronome(bool),
    PlayOn(bool),
    NoteOn { channel: u32, key: u8, velocity: f32 },
    NoteOff { channel: u32, key: u8 },
    Midi { channel: u32, data: [u8; 3] },
    LiveChannel(Option<u32>),
    Preview(Option<Arc<Sample>>),
    Panic,
    Link { channel: u8, controller: u8, on: bool },
    Touch(ParamRef, bool),
    Focus(Option<Focus>),
    ShareAbove(f32),
    Measure(u64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveNote {
    pub channel: u32,
    pub key: u8,
    pub velocity: f32,
    pub on: bool,
    pub tick: f64,
    pub seconds: f64,
    pub running: bool,
    pub recording: bool,
}

pub enum Reply {
    Graph(Box<Graph>),
    Score(Box<Score>),
    Sample(Arc<Sample>),
    Live(LiveNote),
    Control([u8; 3]),
    Pad(u8),
    RoundTrip(u64, Option<u32>),
}

#[derive(Clone, Copy)]
struct Active {
    id: u32,
    channel: u32,
    end: f64,
}

#[derive(Clone, Copy)]
struct Held {
    id: u32,
    from: u32,
    channel: u32,
    key: u8,
    wait: f64,
}

#[derive(Clone, Copy)]
struct Pressed {
    channel: u32,
    key: u8,
    velocity: f32,
}

#[derive(Clone, Copy)]
struct Later {
    wait: f64,
    channel: u32,
    action: Action,
}

#[derive(Default)]
struct Click {
    phase: f32,
    level: f32,
    hertz: f32,
}

struct Preview {
    sample: Arc<Sample>,
    position: f64,
}

pub struct Engine {
    rate: f32,
    messages: Consumer<Message>,
    replies: Producer<Reply>,
    shared: Arc<Shared>,
    graph: Box<Graph>,
    score: Box<Score>,
    crew: Arc<Crew>,
    work: f32,
    shares_above: f32,
    measured: Option<u64>,
    focus: Option<Focus>,
    scratch: Box<[Scratch]>,
    playing: bool,
    recording: bool,
    metronome: bool,
    plays_on: bool,
    count_in: f64,
    waits: bool,
    pedal: bool,
    let_go: Vec<(u32, u8)>,
    position: f64,
    cursor: usize,
    next_id: u32,
    active: Vec<Active>,
    held: Vec<Held>,
    pressed: Vec<Pressed>,
    later: Vec<Later>,
    idle: f64,
    dice: u32,
    tap: Producer<[f32; 4]>,
    events: Vec<Timed>,
    live_channel: Option<u32>,
    click: Click,
    preview: Option<Preview>,
    frame: u64,
    links: [u128; 16],
    touched: Vec<ParamRef>,
    sent: Vec<MidiIn>,
}

fn whole_frames(ticks: f64, step: f64) -> f64 {
    (ticks / step - CLOSE).ceil()
}

impl Engine {
    pub fn new(
        rate: f32,
        messages: Consumer<Message>,
        replies: Producer<Reply>,
        tap: Producer<[f32; 4]>,
        shared: Arc<Shared>,
    ) -> Self {
        zeststepper_dsp::reader::prepare();
        Self {
            rate,
            messages,
            replies,
            shared,
            graph: Box::default(),
            score: Box::default(),
            crew: Arc::default(),
            work: 0.0,
            shares_above: WORTH_SHARING,
            measured: None,
            focus: None,
            scratch: (0..=MOST_HELPERS).map(|_| Scratch::default()).collect(),
            playing: false,
            recording: false,
            metronome: false,
            plays_on: false,
            count_in: 0.0,
            waits: false,
            pedal: false,
            let_go: Vec::with_capacity(128),
            position: 0.0,
            cursor: 0,
            next_id: 0,
            active: Vec::with_capacity(ACTIVE),
            held: Vec::with_capacity(256),
            pressed: Vec::with_capacity(PRESSED),
            later: Vec::with_capacity(LATER),
            idle: 0.0,
            dice: 1,
            tap,
            events: Vec::with_capacity(EVENTS),
            live_channel: None,
            click: Click::default(),
            preview: None,
            frame: 0,
            links: [0; 16],
            touched: Vec::with_capacity(TOUCHED),
            sent: Vec::with_capacity(SENT),
        }
    }

    pub fn rate(&self) -> f32 {
        self.rate
    }

    pub fn crew(&self) -> &Arc<Crew> {
        &self.crew
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn is_running(&self) -> bool {
        self.playing && self.count_in <= 0.0 && !self.waits
    }

    pub fn is_recording(&self) -> bool {
        self.recording
    }

    pub fn tick(&self) -> f64 {
        self.position
    }

    pub fn seconds(&self) -> f64 {
        self.score.tempo.seconds_at(self.position)
    }

    pub fn bpm(&self) -> f64 {
        self.score.tempo.bpm_at(self.position)
    }

    pub fn meter(&self) -> zeststepper_model::Meter {
        self.score.meters.at(self.position).meter
    }

    pub fn set_playing(&mut self, on: bool) {
        self.handle(if on { Message::Play(Start::Now) } else { Message::Stop });
    }

    pub fn link_count(&self) -> u32 {
        self.links.iter().map(|l| l.count_ones()).sum()
    }

    pub fn latency(&self) -> usize {
        self.graph.latency
    }

    pub fn track_latency(&self, index: usize) -> usize {
        self.graph.tracks.get(index).map_or(0, |t| t.latency)
    }

    pub fn sent_midi(&self) -> &[MidiIn] {
        &self.sent
    }

    pub fn track_ports(&mut self, id: u64) -> Option<&mut crate::graph::TrackPorts> {
        self.graph.tracks.iter_mut().find(|t| t.id == id)?.ports.as_deref_mut()
    }

    pub fn track_output(&self, index: usize) -> Option<&crate::graph::Stereo> {
        self.graph.tracks.get(index).map(|t| &t.buffer)
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], midi: &[MidiIn]) {
        let started = Instant::now();
        flush_denormals();
        self.sent.clear();
        let heard = midi.iter().filter(|m| (0x80..0xf0).contains(&m.data[0])).count();
        self.shared.midi.fetch_add(heard as u32, Relaxed);
        self.receive();
        let mut done = 0;
        while done < left.len() {
            let frames = self.block(&mut left[done..], &mut right[done..], midi, done);
            let sent = &mut self.sent;
            self.graph.take_midi(&mut |event| {
                if sent.len() < sent.capacity() {
                    sent.push(MidiIn { offset: done as u32 + event.offset, data: event.data });
                }
            });
            done += frames;
        }
        self.finish_measuring();
        self.sent.sort_unstable_by_key(|m| (m.offset, m.data[0] & 0xf0 == 0x90));
        self.report(started, left.len());
    }

    fn report(&mut self, started: Instant, frames: usize) {
        let meter = self.meter();
        let shared = &self.shared;
        let load = started.elapsed().as_secs_f32() * self.rate / frames.max(1) as f32;
        let last = shared.load.load();
        shared.load.store(if load > last { load } else { last + (load - last) * 0.02 });
        shared.playing.store(self.playing || self.count_in > 0.0, Relaxed);
        shared.recording.store(self.recording, Relaxed);
        shared.waiting.store(self.playing && self.waits, Relaxed);
        shared.counting.store(self.count_in > 0.0, Relaxed);
        shared.tick.store(self.position);
        shared.seconds.store(self.score.tempo.seconds_at(self.position));
        shared.bpm.store(self.score.tempo.bpm_at(self.position));
        shared.beats.store(meter.beats, Relaxed);
        shared.unit.store(meter.unit, Relaxed);
        shared.latency.store(self.graph.latency as u32, Relaxed);
    }

    fn finish_measuring(&mut self) {
        let Some(id) = self.measured else { return };
        let Some(insert) = self.graph.insert(id) else {
            self.measured = None;
            return;
        };
        if let Some(frames) = insert.result() {
            self.measured = None;
            self.reply(Reply::RoundTrip(id, frames));
        }
    }

    pub fn insert(&mut self, id: u64) -> Option<&mut crate::insert::Insert> {
        self.graph.insert(id)
    }

    fn receive(&mut self) {
        while self.replies.slots() >= 8 {
            let Ok(message) = self.messages.pop() else { break };
            self.handle(message);
        }
    }

    fn reply(&mut self, reply: Reply) {
        if let Err(rtrb::PushError::Full(reply)) = self.replies.push(reply) {
            std::mem::forget(reply);
        }
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::Update { graph, score } => {
                let rebuilt = graph.is_some();
                if let Some(graph) = graph {
                    self.replace_graph(graph);
                }
                if let Some(mut score) = score {
                    score.keep_levels(&self.score);
                    let old = std::mem::replace(&mut self.score, score);
                    if !rebuilt {
                        self.drop_modulators(&old);
                    }
                    self.reply(Reply::Score(old));
                    self.find_place();
                }
                self.open_effects(false);
            }
            Message::Param(param, value) => self.set(param, value),
            Message::Play(start) => {
                self.playing = true;
                self.dice = 1;
                self.waits = start == Start::FirstNote;
                self.count_in = if start == Start::AfterOneBar { self.meter().ticks_per_bar() as f64 } else { 0.0 };
                self.find_place();
                self.open_effects(true);
            }
            Message::Stop => {
                self.playing = false;
                self.waits = false;
                self.count_in = 0.0;
                self.release_active();
                self.touched.clear();
                self.restore_automation();
            }
            Message::Seek(tick) => {
                self.release_active();
                self.position = tick.max(0.0);
                self.find_place();
                self.open_effects(true);
            }
            Message::Record(on) => self.recording = on,
            Message::Metronome(on) => self.metronome = on,
            Message::PlayOn(on) => self.plays_on = on,
            Message::NoteOn { channel, key, velocity } => self.live_on(channel, key, velocity, 0),
            Message::NoteOff { channel, key } => self.live_off(channel, key, 0),
            Message::Midi { channel, data } => self.push(0, channel, Action::Raw(data)),
            Message::LiveChannel(channel) => {
                if self.live_channel != channel {
                    self.leave_channel();
                }
                self.live_channel = channel;
            }
            Message::Preview(sample) => {
                let new = sample.map(|sample| Preview { sample, position: 0.0 });
                if let Some(old) = std::mem::replace(&mut self.preview, new) {
                    self.reply(Reply::Sample(old.sample));
                }
            }
            Message::Panic => {
                self.active.clear();
                self.held.clear();
                self.pressed.clear();
                self.let_go.clear();
                self.pedal = false;
                self.shared.keys.iter().for_each(|k| k.store(0, Relaxed));
                self.later.clear();
                self.graph.channels.iter_mut().for_each(|c| c.device.stop(0));
            }
            Message::Link { channel, controller, on } => {
                let bit = 1u128 << (controller & 0x7f);
                let links = &mut self.links[channel as usize & 0xf];
                *links = if on { *links | bit } else { *links & !bit };
            }
            Message::Focus(focus) => self.focus = focus,
            Message::Measure(id) => {
                if let Some(insert) = self.graph.insert(id) {
                    insert.measure();
                    self.measured = Some(id);
                }
            }
            Message::ShareAbove(load) => self.shares_above = load,
            Message::Touch(param, on) => {
                self.touched.retain(|p| *p != param);
                if on && self.touched.len() < TOUCHED {
                    self.touched.push(param);
                }
            }
        }
    }

    fn replace_graph(&mut self, mut graph: Box<Graph>) {
        let moved = |old: u32| {
            graph.channels.iter().position(|c| matches!(c.origin, Origin::Kept(i) if i == old as usize)).map(|i| i as u32)
        };
        self.active.retain_mut(|a| moved(a.channel).map(|to| a.channel = to).is_some());
        self.held.retain_mut(|h| {
            let places = moved(h.from).zip(moved(h.channel));
            places.map(|(from, to)| (h.from, h.channel) = (from, to)).is_some()
        });
        self.pressed.retain_mut(|p| moved(p.channel).map(|to| p.channel = to).is_some());
        self.let_go.retain_mut(|l| moved(l.0).map(|to| l.0 = to).is_some());
        self.later.retain_mut(|l| moved(l.channel).map(|to| l.channel = to).is_some());
        self.events.retain_mut(|e| moved(e.channel).map(|to| e.channel = to).is_some());
        self.touched.clear();
        graph.take_devices(&mut self.graph);
        let sent = &mut self.sent;
        self.graph.close_midi(&mut |event| {
            if sent.len() < sent.capacity() {
                sent.push(MidiIn { offset: 0, data: event.data });
            }
        });
        let old = std::mem::replace(&mut self.graph, graph);
        self.reply(Reply::Graph(old));
    }

    fn find_place(&mut self) {
        let position = self.position;
        self.cursor = self.score.notes.partition_point(|n| n.start < position - CLOSE);
    }

    fn push(&mut self, offset: usize, channel: u32, mut action: Action) {
        if let (Action::On(NoteOn { key, .. }) | Action::Slide(key, _), Some(zone)) = (&mut action, self.score.zones.get(channel as usize)) {
            if !zone.takes(*key) {
                return;
            }
            *key = zone.moved(*key);
        }
        if self.events.len() < self.events.capacity() {
            self.events.push(Timed { offset: offset as u32, channel, action });
        }
    }

    fn release_active(&mut self) {
        while let Some(note) = self.active.pop() {
            self.push(0, note.channel, Action::Off(note.id));
        }
    }

    fn restore_automation(&mut self) {
        for i in 0..self.score.automation.len() {
            let lane = &self.score.automation[i];
            let (target, base) = (lane.target, lane.base);
            self.set(target, base);
        }
    }

    fn open_effects(&mut self, at_once: bool) {
        let ends = self.looped().filter(|(start, end)| self.position < *end && self.position + LEAD >= *end - CLOSE && end > start);
        let tick = ends.map_or(self.position + LEAD, |(start, _)| start) + CLOSE;
        for opening in &self.score.openings {
            self.graph.open(opening.slot, opening.is_open(tick), at_once);
        }
    }

    fn set(&mut self, param: ParamRef, value: f32) {
        match self.score.modulators.iter_mut().find(|m| m.target == param) {
            Some(lane) => lane.base = value,
            None => self.graph.set(param, value),
        }
    }

    fn drop_modulators(&mut self, old: &Score) {
        for lane in &old.modulators {
            if !self.score.modulators.iter().any(|m| m.target == lane.target) {
                self.graph.set(lane.target, lane.base);
            }
        }
    }

    fn modulate(&mut self, frames: usize, running: bool, step: f64) {
        let tick = if running { self.position } else { self.idle };
        for lane in &mut self.score.modulators {
            let mut sum = lane.spec.to_unit(lane.base);
            for (depth, source) in &mut lane.parts {
                sum += *depth
                    * match source {
                        ModSource::Lfo { wave, ticks, phase, skew } => wave.at(tick / *ticks + *phase, *skew),
                        ModSource::Follow { track, attack, release, level } => {
                            let Some(track) = self.graph.tracks.get(*track) else { continue };
                            let peak = |side: &[f32]| side[..frames].iter().fold(0.0f32, |a, x| a.max(x.abs()));
                            let now = peak(&track.buffer[0]).max(peak(&track.buffer[1])).min(1.0);
                            let time = if now > *level { *attack } else { *release };
                            let keep = (-(frames as f32) / (time.max(0.001) * self.rate)).exp();
                            *level = now + (*level - now) * keep;
                            *level
                        }
                        ModSource::Note { channel, value, glide, level, wanted } => {
                            let mine = self.events.iter().rev().filter(|e| e.channel == *channel);
                            let started = mine.filter_map(|e| if let Action::On(on) = e.action { Some(on) } else { None }).next();
                            if let Some(on) = started {
                                *wanted = match value {
                                    NoteValue::Velocity => on.velocity,
                                    NoteValue::Key => ((on.key - 60.0) / 60.0).clamp(-1.0, 1.0),
                                    NoteValue::Pan => on.pan,
                                    NoteValue::X => on.feel.x,
                                    NoteValue::Y => on.feel.y,
                                };
                            }
                            let keep = if *glide > 0.0 { (-(frames as f32) / (*glide * self.rate)).exp() } else { 0.0 };
                            *level = *wanted + (*level - *wanted) * keep;
                            *level
                        }
                    };
            }
            self.graph.set(lane.target, lane.spec.from_unit(sum));
        }
        self.idle += frames as f64 * step;
    }

    fn player(&self, channel: u32) -> (zeststepper_model::Arp, zeststepper_model::Echo) {
        self.score.players.get(channel as usize).copied().unwrap_or_default()
    }

    fn after(&mut self, wait: f64, channel: u32, action: Action) {
        if self.later.len() < self.later.capacity() {
            self.later.push(Later { wait, channel, action });
        }
    }

    fn play_later(&mut self, frames: usize, step: f64) {
        let mut i = 0;
        while i < self.later.len() {
            let Later { wait, channel, action } = self.later[i];
            let at = (wait / step).round();
            if at < frames as f64 {
                self.later.swap_remove(i);
                self.push(at.max(0.0) as usize, channel, action);
            } else {
                self.later[i].wait -= frames as f64 * step;
                i += 1;
            }
        }
    }

    fn arpeggiate(&mut self, frames: usize, running: bool, step: f64) {
        for i in 0..self.pressed.len() {
            let channel = self.pressed[i].channel;
            if self.pressed[..i].iter().any(|p| p.channel == channel) {
                continue;
            }
            let (arp, echo) = self.player(channel);
            let tick = if running { self.position } else { self.idle };
            let turn = ((tick - step * 0.5) / arp.ticks() + CLOSE).ceil();
            let into = ((turn * arp.ticks() - tick) / step).round();
            if into >= frames as f64 {
                continue;
            }
            let at = into.max(0.0) as usize;
            let count = self.pressed.iter().filter(|p| p.channel == channel).count();
            let first = turn.max(0.0) as usize;
            let chosen = if arp.order == Order::Chord { 0..count } else { 0..1 };
            for n in chosen {
                let place = if arp.order == Order::Chord { n } else { pick(arp.order, first, count * arp.octaves()) };
                let octave = if arp.order == Order::Chord { first % arp.octaves() } else { place / count };
                let Some(note) = self.nth_pressed(channel, place % count, arp.order == Order::Played) else { continue };
                let key = note.key as f32 + octave as f32 * 12.0;
                let mut number = 0;
                while let Some(to) = self.target(channel, number) {
                    number += 1;
                    let id = self.fresh_id();
                    self.push(at, to, Action::On(NoteOn { id, key, velocity: note.velocity, pan: 0.0, ..Default::default() }));
                    let length = into.max(0.0) * step + arp.ticks() * arp.gate();
                    self.after(length, to, Action::Off(id));
                    for (turn, level) in echo.turns() {
                        let (wait, id) = (echo.time as f64 * turn as f64, self.fresh_id());
                        let key = key + echo.keys as f32 * turn as f32;
                        let on = NoteOn { id, key, velocity: note.velocity * level, pan: 0.0, ..Default::default() };
                        self.after(into.max(0.0) * step + wait, to, Action::On(on));
                        self.after(length + wait, to, Action::Off(id));
                    }
                }
            }
        }
    }

    fn nth_pressed(&self, channel: u32, n: usize, as_played: bool) -> Option<Pressed> {
        let mut own = self.pressed.iter().filter(|p| p.channel == channel);
        if as_played {
            return own.nth(n).copied();
        }
        own.clone().find(|p| own.clone().filter(|other| other.key < p.key).count() == n).or_else(|| own.next()).copied()
    }

    fn live_on(&mut self, channel: u32, key: u8, velocity: f32, offset: usize) {
        self.waits = false;
        self.let_go.retain(|l| *l != (channel, key));
        self.live_off(channel, key, offset);
        if Some(channel) == self.live_channel {
            self.shared.press(key, true);
        }
        let (arp, echo) = self.player(channel);
        if arp.order != Order::Off {
            if self.pressed.is_empty() && !self.is_running() {
                self.idle = 0.0;
            }
            if self.pressed.len() < self.pressed.capacity() {
                self.pressed.push(Pressed { channel, key, velocity });
            }
            self.report_live(channel, key, velocity, true, offset);
            return;
        }
        let mut number = 0;
        while let Some(to) = self.target(channel, number) {
            number += 1;
            if self.held.len() == self.held.capacity() {
                break;
            }
            let id = self.fresh_id();
            self.held.push(Held { id, from: channel, channel: to, key, wait: 0.0 });
            self.push(offset, to, Action::On(NoteOn { id, key: key as f32, velocity, pan: 0.0, ..Default::default() }));
            for (turn, level) in echo.turns() {
                if self.held.len() == self.held.capacity() {
                    break;
                }
                let (wait, id) = (echo.time as f64 * turn as f64, self.fresh_id());
                let on = NoteOn { id, key: key as f32 + echo.keys as f32 * turn as f32, velocity: velocity * level, pan: 0.0, ..Default::default() };
                self.held.push(Held { id, from: channel, channel: to, key, wait });
                self.after(wait, to, Action::On(on));
            }
        }
        self.report_live(channel, key, velocity, true, offset);
    }

    fn leave_channel(&mut self) {
        let Some(channel) = self.live_channel else { return };
        self.let_go.retain(|l| l.0 != channel);
        loop {
            let held = self.held.iter().find(|h| h.from == channel).map(|h| h.key);
            let Some(key) = held.or_else(|| self.pressed.iter().find(|p| p.channel == channel).map(|p| p.key)) else { return };
            self.live_off(channel, key, 0);
        }
    }

    fn let_go(&mut self, channel: u32, key: u8, offset: usize) {
        if Some(channel) == self.live_channel {
            self.shared.press(key, false);
        }
        if !self.pedal || self.let_go.len() == self.let_go.capacity() {
            self.live_off(channel, key, offset);
        } else if !self.let_go.contains(&(channel, key)) {
            self.let_go.push((channel, key));
        }
    }

    fn press_pedal(&mut self, on: bool, offset: usize) {
        self.pedal = on;
        if on {
            return;
        }
        while let Some((channel, key)) = self.let_go.pop() {
            self.live_off(channel, key, offset);
        }
    }

    fn live_off(&mut self, channel: u32, key: u8, offset: usize) {
        if Some(channel) == self.live_channel {
            self.shared.press(key, false);
        }
        let mut found = false;
        if let Some(at) = self.pressed.iter().position(|p| p.channel == channel && p.key == key) {
            self.pressed.remove(at);
            found = true;
        }
        while let Some(at) = self.held.iter().position(|h| h.from == channel && h.key == key) {
            let held = self.held.swap_remove(at);
            if held.wait > 0.0 {
                self.after(held.wait, held.channel, Action::Off(held.id));
            } else {
                self.push(offset, held.channel, Action::Off(held.id));
            }
            found = true;
        }
        if found {
            self.report_live(channel, key, 0.0, false, offset);
        }
    }

    fn fresh_id(&mut self) -> u32 {
        self.next_id = self.next_id.wrapping_add(1);
        self.next_id
    }

    fn target(&self, channel: u32, number: usize) -> Option<u32> {
        match number.checked_sub(1) {
            None => Some(channel),
            Some(i) => self.graph.channels.get(channel as usize)?.also.get(i).copied(),
        }
    }

    fn report_live(&mut self, channel: u32, key: u8, velocity: f32, on: bool, offset: usize) {
        let running = self.is_running();
        let tick = self.position + if running { offset as f64 * self.ticks_per_frame() } else { 0.0 };
        let is_early = self.count_in > 0.0 && self.count_in <= EARLY;
        let recording = (running || is_early) && self.recording;
        let seconds = (self.frame + offset as u64) as f64 / self.rate as f64;
        let _ = self.replies.push(Reply::Live(LiveNote { channel, key, velocity, on, tick, seconds, running, recording }));
    }

    fn ticks_per_frame(&self) -> f64 {
        self.score.tempo.bpm_at(self.position) * TICKS_PER_QUARTER as f64 / (60.0 * self.rate as f64)
    }

    fn looped(&self) -> Option<(f64, f64)> {
        self.score.looped.filter(|_| !self.plays_on)
    }

    fn wrap_position(&mut self) {
        if let Some((start, end)) = self.looped()
            && self.position >= end - CLOSE
            && end > start
        {
            let over = (self.position - end).max(0.0);
            self.release_active();
            self.position = start;
            self.find_place();
            self.position = start + over % (end - start);
        } else if self.score.looped.is_none() && self.position >= self.score.length {
            self.playing = false;
            self.release_active();
        }
    }

    fn frames_until(&self, step: f64) -> usize {
        let loop_end = self.looped().map(|l| l.1);
        let change = self.score.tempo.next_change(self.position);
        let end = loop_end.or(Some(self.score.length));
        let jumps = &self.score.jumps;
        let jump = jumps.get(jumps.partition_point(|tick| *tick <= self.position + CLOSE)).copied();
        [end, change, jump].into_iter().flatten().fold(BLOCK, |frames, stop| {
            let left = whole_frames(stop - self.position, step);
            if left >= 1.0 { frames.min(left as usize) } else { frames }
        })
    }

    fn block(&mut self, left: &mut [f32], right: &mut [f32], midi: &[MidiIn], done: usize) -> usize {
        let mut frames = left.len().min(BLOCK);
        if self.waits {
            let presses = midi.iter().filter(|m| m.offset as usize >= done && m.data[0] & 0xf0 == 0x90 && m.data[2] > 0);
            match presses.map(|m| m.offset as usize - done).min() {
                Some(0) => self.waits = false,
                Some(first) => frames = frames.min(first),
                None => {}
            }
        }
        if self.is_running() {
            self.wrap_position();
        }
        let running = self.is_running();
        let step = self.ticks_per_frame();
        if running {
            frames = frames.min(self.frames_until(step));
        } else if self.count_in > 0.0 {
            frames = frames.min(whole_frames(self.count_in, step).max(1.0) as usize);
        }
        self.read_midi(midi, done, frames);
        let end = self.position + frames as f64 * step;
        if running {
            self.open_effects(false);
            self.automate(frames, step);
            self.collect_notes(end, step, frames);
        }
        self.arpeggiate(frames, running, step);
        self.play_later(frames, step);
        self.modulate(frames, running, step);
        let time = self.time(running);
        let context = Context { bpm: time.bpm as f32, playing: running, quarter: time.quarter };
        let block = Block {
            done,
            frames,
            rate: self.rate,
            seconds: self.score.tempo.seconds_at(self.position),
            context: &context,
            time: &time,
            events: &self.events,
            audio: if running { &self.score.audio } else { &[] },
            focus: self.focus,
        };
        let is_shared = self.graph.offline || self.work >= self.shares_above;
        self.graph.render(&self.crew, is_shared, &block, &mut self.scratch);
        self.events.clear();
        let work = self.crew.take_work() * self.rate / frames as f32;
        self.work += (work - self.work) * 0.05;
        let (left, right) = (&mut left[..frames], &mut right[..frames]);
        match self.graph.output() {
            Some([a, b]) => {
                left.copy_from_slice(&a[..frames]);
                right.copy_from_slice(&b[..frames]);
            }
            None => {
                left.fill(0.0);
                right.fill(0.0);
            }
        }
        self.listen(left, right);
        self.play_extras(left, right, running, step);
        if running {
            self.position = end;
        } else if self.count_in > 0.0 {
            let left = self.count_in - frames as f64 * step;
            self.count_in = if left > CLOSE { left } else { 0.0 };
        }
        self.shared.voices.store((self.active.len() + self.held.len()) as u32, Relaxed);
        self.frame += frames as u64;
        frames
    }

    fn listen(&mut self, left: &[f32], right: &[f32]) {
        if self.tap.is_abandoned() {
            return;
        }
        let heard = self.focus.and_then(|f| self.graph.tracks.get(f.track as usize)).map(|t| &t.heard);
        let count = left.len().min(self.tap.slots());
        for i in 0..count {
            let (a, b) = heard.map_or((0.0, 0.0), |[a, b]| (a[i], b[i]));
            let _ = self.tap.push([left[i], right[i], a, b]);
        }
    }

    fn read_midi(&mut self, midi: &[MidiIn], done: usize, frames: usize) {
        for message in midi {
            let at = message.offset as usize;
            if at < done || at >= done + frames {
                continue;
            }
            let [status, key, value] = message.data;
            if status & 0xf0 == 0xb0 {
                let _ = self.replies.push(Reply::Control(message.data));
                if self.links[status as usize & 0xf] & (1 << (key & 0x7f)) != 0 {
                    continue;
                }
            }
            if status & 0xf0 == 0xb0 && key == PEDAL {
                self.press_pedal(value >= 64, at - done);
            }
            let Some(channel) = self.live_channel else {
                if status & 0xf0 == 0x90 && value > 0 {
                    let _ = self.replies.push(Reply::Pad(key & 0x7f));
                }
                continue;
            };
            match status & 0xf0 {
                0x90 if value > 0 => self.live_on(channel, key & 0x7f, value as f32 / 127.0, at - done),
                0x80 | 0x90 => self.let_go(channel, key & 0x7f, at - done),
                0xa0..=0xe0 => self.push(at - done, channel, Action::Raw(message.data)),
                _ => {}
            }
        }
    }

    fn automate(&mut self, frames: usize, step: f64) {
        let start = self.position + step * 0.001;
        for i in 0..self.score.automation.len() {
            let lane = &self.score.automation[i];
            if !self.touched.contains(&lane.target) {
                let (target, value) = (lane.target, lane.value_at(start));
                self.set(target, value);
            }
        }
        for offset in (PART..frames).step_by(PART) {
            for lane in &self.score.automation {
                if self.touched.contains(&lane.target) || self.score.modulators.iter().any(|m| m.target == lane.target) {
                    continue;
                }
                if let Some((plugin, index)) = self.graph.plugin(lane.target) {
                    plugin.set_param_at(index, lane.value_at(start + offset as f64 * step), offset);
                }
            }
        }
    }

    fn collect_notes(&mut self, end: f64, step: f64, frames: usize) {
        let place = |tick: f64, position: f64| (((tick - position) / step).round().max(0.0) as usize).min(frames - 1);
        loop {
            let first = self.active.iter().enumerate().min_by(|a, b| a.1.end.total_cmp(&b.1.end));
            let off = first.filter(|(_, a)| a.end <= end).map(|(i, a)| (i, a.end));
            let on = self.score.notes.get(self.cursor).copied().filter(|n| n.start < end - CLOSE);
            match (off, on) {
                (Some((index, tick)), on) if on.is_none_or(|n| tick <= n.start) => {
                    let note = self.active.swap_remove(index);
                    self.push(place(tick, self.position), note.channel, Action::Off(note.id));
                }
                (_, Some(note)) => {
                    self.cursor += 1;
                    if note.chance < 1.0 && self.roll() >= note.chance {
                        continue;
                    }
                    let at = place(note.start, self.position);
                    let mut number = 0;
                    while let Some(channel) = self.target(note.channel, number) {
                        number += 1;
                        if note.slide {
                            let frames = ((note.end - note.start) / step) as f32;
                            self.push(at, channel, Action::Slide(note.key, frames));
                            continue;
                        }
                        if self.active.len() == self.active.capacity() {
                            break;
                        }
                        let id = self.fresh_id();
                        self.active.push(Active { id, channel, end: note.end.max(note.start + 1.0) });
                        let on = NoteOn { id, key: note.key, velocity: note.velocity, pan: note.pan, feel: note.feel };
                        self.push(at, channel, Action::On(on));
                    }
                }
                _ => break,
            }
        }
    }

    fn roll(&mut self) -> f32 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 17;
        self.dice ^= self.dice << 5;
        (self.dice >> 8) as f32 / (1 << 24) as f32
    }

    fn time(&self, running: bool) -> TimeInfo {
        let meter = self.meter();
        let quarter = TICKS_PER_QUARTER as f64;
        let (loop_start, loop_end) = self.looped().unwrap_or_default();
        TimeInfo {
            sample_rate: self.rate as f64,
            frame: (self.score.tempo.seconds_at(self.position) * self.rate as f64).round().max(0.0) as u64,
            bpm: self.score.tempo.bpm_at(self.position),
            quarter: self.position / quarter,
            loop_start: loop_start / quarter,
            loop_end: loop_end / quarter,
            beats_per_bar: meter.beats,
            beat_unit: meter.unit,
            playing: running as u32,
            recording: (running && self.recording) as u32,
        }
    }

    fn play_extras(&mut self, left: &mut [f32], right: &mut [f32], running: bool, step: f64) {
        let counting = self.count_in > 0.0;
        if (running && self.metronome) || counting || self.click.level > 0.0 {
            let now = self.meter();
            let start = if counting { now.ticks_per_bar() as f64 - self.count_in } else { self.position };
            let sounding = (running && self.metronome) || counting;
            let keep = decay_factor(0.012, self.rate);
            for i in 0..left.len() {
                let at = start + i as f64 * step;
                let part = self.score.meters.at(at + CLOSE);
                let (meter, begin) = if counting { (now, 0.0) } else { (part.meter, part.tick as f64) };
                let (bar, beat) = (meter.ticks_per_bar() as f64, meter.ticks_per_beat() as f64);
                let into = (at + CLOSE - begin) % beat;
                if sounding && into < step {
                    let first = (at + CLOSE - begin) % bar < beat;
                    self.click = Click { phase: 0.0, level: 0.5, hertz: if first { 1760.0 } else { 1175.0 } };
                }
                let x = (self.click.phase * TAU).sin() * self.click.level;
                self.click.phase = wrap(self.click.phase + self.click.hertz / self.rate);
                self.click.level = if self.click.level > 1e-4 { self.click.level * keep } else { 0.0 };
                left[i] += x;
                right[i] += x;
            }
        }
        let Some(preview) = &mut self.preview else { return };
        let speed = (preview.sample.rate / self.rate) as f64;
        for (l, r) in left.iter_mut().zip(right) {
            let (a, b) = preview.sample.heard(preview.position, speed, None);
            *l += a * 0.7;
            *r += b * 0.7;
            preview.position += speed;
        }
        if preview.position >= preview.sample.len() as f64
            && let Some(old) = self.preview.take()
        {
            self.reply(Reply::Sample(old.sample));
        }
    }
}
