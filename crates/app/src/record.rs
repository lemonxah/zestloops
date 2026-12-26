use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::sync::atomic::Ordering::Relaxed;

use iced::widget::{checkbox, container, row};
use iced::{Alignment, Element, Length};
use serde::{Deserialize, Serialize};
use zeststepper_engine::Start;
use zeststepper_engine::engine::Message as Command;
use zeststepper_engine::live::{Open, Take, Taken, snap};
use zeststepper_model::{
    ChannelId, ClipId, ClipSource, MAX_STEPS, Note, PatternId, TICKS_PER_QUARTER, TICKS_PER_STEP, Tick,
};

use crate::app::App;
use crate::edit::free_lane;
use crate::kit::{SMALL, choose, dot, label, text_button, tip};
use crate::message::{Dock, Message, SettingsAct};
use crate::notes::ChannelName;
use crate::theme::{self, Look, colors};

const SHORTEST: Tick = 30;
const COARSEST: Tick = TICKS_PER_STEP * 4;
const LIT: std::time::Duration = std::time::Duration::from_millis(150);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Begins {
    Now,
    #[default]
    AfterOneBar,
    FirstNote,
}

impl Begins {
    pub const ALL: [Self; 3] = [Self::Now, Self::AfterOneBar, Self::FirstNote];
}

impl fmt::Display for Begins {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Now => "At once",
            Self::AfterOneBar => "After one bar",
            Self::FirstNote => "With the first note",
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AtEnd {
    #[default]
    ByContent,
    Turns,
    Grows,
}

impl AtEnd {
    pub const ALL: [Self; 3] = [Self::ByContent, Self::Turns, Self::Grows];
}

impl fmt::Display for AtEnd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ByContent => "Go on if it was empty",
            Self::Turns => "Go round again",
            Self::Grows => "Go on",
        })
    }
}

#[derive(Debug, Clone, Copy)]
struct Tape {
    pattern: PatternId,
    steps: usize,
    clip: Option<ClipId>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PressedKeys(pub u128);

#[derive(Debug, Default)]
pub struct Recorder {
    take: Take,
    fresh: HashSet<(ChannelId, Tick, u8)>,
    passed: Option<f64>,
    tape: Option<Tape>,
    was_empty: bool,
    is_on: bool,
    count: usize,
    revision: u64,
    seen_from: f64,
}

impl App {
    pub fn is_waiting(&self) -> bool {
        self.is_playing() && self.controller.shared.waiting.load(Relaxed)
    }

    pub fn is_counting(&self) -> bool {
        self.is_playing() && self.controller.shared.counting.load(Relaxed)
    }

    pub fn starts(&self) -> Start {
        match self.settings.begins {
            _ if !self.record => Start::Now,
            Begins::Now => Start::Now,
            Begins::AfterOneBar => Start::AfterOneBar,
            Begins::FirstNote if self.record_audio => Start::Now,
            Begins::FirstNote => Start::FirstNote,
        }
    }

    pub fn plays_on(&self) -> bool {
        let is_open = self.project().loop_region.is_none();
        let sound = !self.audio_takes.is_empty() && (self.settings.punches || is_open);
        sound || (self.record && self.song_mode && is_open)
    }

    pub fn follow_recording(&mut self) {
        let is_on = self.record && self.is_playing();
        if is_on == self.recorder.is_on {
            return;
        }
        if !is_on {
            return self.finish_recording();
        }
        self.history.end_gesture();
        let was_empty = self.current_pattern().notes.values().all(Vec::is_empty);
        self.recorder = Recorder { is_on, was_empty, revision: self.history.revision(), seen_from: self.notes.from, ..Recorder::default() };
    }

    pub fn finish_recording(&mut self) {
        if !self.recorder.is_on {
            return;
        }
        let now = self.tick();
        for open in self.recorder.take.open().to_vec() {
            self.write_note(open, now, open.seconds);
        }
        let Recorder { tape, count, revision, seen_from, .. } = std::mem::take(&mut self.recorder);
        if let Some(tape) = tape {
            self.cut_tape(tape);
        }
        self.history.end_gesture();
        if self.notes.from != seen_from {
            self.show_notes();
        }
        if count > 0 {
            let notes = if count == 1 { "1 note".into() } else { format!("{count} notes") };
            let pattern = &self.current_pattern().name;
            self.toast(format!("Recorded {notes} into {pattern}"));
        } else if revision == self.history.revision() && self.motions.list.is_empty() && !self.record_audio {
            let why = if self.keyboards.is_empty() { ". No MIDI keyboard is connected" } else { "" };
            self.toast(format!("Nothing was recorded{why}"));
        }
    }

    fn cut_tape(&mut self, tape: Tape) {
        let bar = self.bar_steps();
        self.drag_edit("recording", "Record notes", |p| {
            let Some(pattern) = p.pattern_mut(tape.pattern) else { return };
            pattern.steps = pattern.steps.min((pattern.last_step().div_ceil(bar) * bar).max(tape.steps));
            let length = pattern.length();
            if let Some(clip) = p.clips.iter_mut().find(|c| Some(c.id) == tape.clip) {
                clip.length = clip.length.min(length);
            }
        });
    }

    fn bar_steps(&self) -> usize {
        (self.project().meter.ticks_per_bar().div_ceil(TICKS_PER_STEP) as usize).max(1)
    }

    fn grows(&self) -> bool {
        match (self.song_mode, self.settings.at_end) {
            (true, _) => self.recorder.tape.is_some_and(|t| t.pattern == self.pattern),
            (false, AtEnd::ByContent) => self.recorder.was_empty,
            (false, end) => end == AtEnd::Grows,
        }
    }

    pub fn wind_tape(&mut self) {
        let has_notes = self.recorder.count > 0 || !self.recorder.take.open().is_empty();
        if !has_notes || self.is_waiting() || self.is_counting() || !self.grows() {
            return;
        }
        let (id, now, bar) = (self.pattern, self.tick(), self.bar_steps());
        let steps = self.current_pattern().steps;
        if steps >= MAX_STEPS {
            return;
        }
        let tape = *self.recorder.tape.get_or_insert(Tape { pattern: id, steps, clip: None });
        let more = (steps + bar).min(MAX_STEPS);
        let clip = self.project().clips.iter().find(|c| Some(c.id) == tape.clip).map(|c| (c.id, c.start, c.end()));
        let end = clip.map_or(self.current_pattern().length(), |c| c.2) as f64;
        let near = (self.project().meter.ticks_per_beat() as f64).min(end / 2.0);
        if now < end - near || now > end + near {
            return;
        }
        let limit = self.project().loop_region.filter(|_| self.song_mode).map(|r| r.1);
        self.drag_edit("recording", "Record notes", |p| {
            let Some((clip, start, _)) = clip else { return p.set_steps(id, more) };
            let whole = more as Tick * TICKS_PER_STEP;
            let length = limit.filter(|end| *end > start).map_or(whole, |end| whole.min(end - start));
            p.set_steps(id, (length.div_ceil(TICKS_PER_STEP) as usize).max(steps));
            if let Some(clip) = p.clips.iter_mut().find(|c| c.id == clip) {
                clip.length = length;
            }
        });
    }

    pub fn show_recorded(&mut self) {
        if !self.recorder.is_on || !self.shows(Dock::Notes) || self.is_waiting() || self.is_counting() {
            return;
        }
        self.follow_recording_place();
    }

    fn place_of(&mut self, tick: f64) -> Option<f64> {
        if !self.song_mode {
            return Some(tick);
        }
        let source = ClipSource::Pattern(self.pattern);
        let inside = |c: &&zeststepper_model::Clip| c.source == source && (c.start as f64) <= tick && tick < c.end() as f64;
        if let Some(clip) = self.project().clips.iter().find(inside) {
            let length = self.current_pattern().length().max(1) as f64;
            return Some((tick - clip.start as f64 + clip.offset as f64) % length);
        }
        let region = self.project().loop_region.filter(|(from, to)| (*from as f64) <= tick && tick < *to as f64);
        let start = region.map_or_else(|| self.project().meter_map().bar_start(tick), |r| r.0);
        let bars = ((tick - start as f64) as Tick / TICKS_PER_STEP) as usize / self.bar_steps() + 1;
        let steps = (bars * self.bar_steps()).min(MAX_STEPS);
        if (tick - start as f64) >= (steps as Tick * TICKS_PER_STEP) as f64 {
            return None;
        }
        let (id, clip) = self.drag_edit("recording", "Record notes", |p| {
            let id = p.add_pattern();
            p.set_steps(id, steps);
            let lane = free_lane(p, start, MAX_STEPS as Tick * TICKS_PER_STEP);
            let clip = p.add_clip(lane, start, steps as Tick * TICKS_PER_STEP, ClipSource::Pattern(id));
            (id, clip)
        });
        self.choose_pattern(id);
        self.recorder.tape = Some(Tape { pattern: id, steps: self.bar_steps(), clip: Some(clip) });
        Some(tick - start as f64)
    }

    fn lateness(&self) -> f64 {
        let frames = self.controller.shared.latency.load(Relaxed) + self.info.frames * 2;
        let bpm = self.controller.shared.bpm.load();
        frames as f64 / self.info.rate.max(1.0) as f64 * bpm / 60.0 * TICKS_PER_QUARTER as f64
    }

    pub fn record_live(&mut self, notes: Vec<(ChannelId, Taken)>) {
        for (channel, live) in notes {
            let heard = self.auditions.iter().position(|a| live.on && *a == (channel, live.key));
            match heard {
                Some(at) => _ = self.auditions.swap_remove(at),
                None => self.played.keep(channel, live),
            }
            if !live.on {
                if let Some(open) = self.recorder.take.release(channel, live.key) {
                    self.write_note(open, live.tick, live.seconds);
                }
                continue;
            }
            let place = if live.recording { self.place_of(live.tick) } else { None };
            if let Some(place) = place {
                let start = (place - self.lateness()).max(0.0);
                self.recorder.take.press(self.pattern, channel, live, start);
            }
        }
    }

    fn write_note(&mut self, open: Open, tick: f64, seconds: f64) {
        let project = self.project();
        let Some(pattern) = project.pattern(open.pattern).map(|p| p.length()) else { return };
        if project.channel(open.channel).is_none() {
            return;
        }
        let clip = self.recorder.tape.and_then(|t| project.clips.iter().find(|c| Some(c.id) == t.clip));
        let limit = project.loop_region.zip(clip).filter(|(region, clip)| region.1 > clip.start).map(|(region, clip)| region.1 - clip.start);
        let grid = if self.settings.lines_up { self.notes.snap.ticks(project.meter).clamp(1, COARSEST) } else { 1 };
        let turn = match (self.song_mode, project.loop_region) {
            (false, _) => Some(pattern as f64),
            (true, region) => region.map(|(from, to)| to as f64 - from as f64),
        };
        let held = open.held(tick, seconds, turn, project.bpm);
        let (start, room) = if self.grows() {
            let start = snap(open.start, grid) % limit.unwrap_or(Tick::MAX);
            (start, limit.unwrap_or(MAX_STEPS as Tick * TICKS_PER_STEP).saturating_sub(start))
        } else {
            let start = snap(open.start, grid) % pattern.max(1);
            (start, pattern - start)
        };
        if room == 0 {
            return;
        }
        let length = snap(held, grid).max(grid.max(SHORTEST)).min(room);
        let note = Note { velocity: open.velocity, ..Note::new(start, length, open.key) };
        self.recorder.fresh.insert((open.channel, note.start, note.key));
        self.recorder.count += 1;
        self.drag_edit("recording", "Record notes", |p| {
            let mut notes = p.pattern(open.pattern).map(|p| p.notes_of(open.channel).to_vec()).unwrap_or_default();
            notes.retain(|n| (n.start, n.key) != (note.start, note.key));
            notes.push(note);
            p.set_notes(open.pattern, open.channel, notes);
        });
    }

    pub fn held_notes(&self, channel: ChannelId) -> Vec<Note> {
        let now = self.tick();
        let pattern = self.current_pattern().length() as f64;
        let open = self.recorder.take.open().iter().filter(|o| (o.pattern, o.channel) == (self.pattern, channel));
        open.map(|open| {
            let held = open.held(now, open.seconds, Some(pattern), self.project().bpm) as Tick;
            Note { velocity: open.velocity, ..Note::new(open.start as Tick, held.max(SHORTEST), open.key) }
        })
        .collect()
    }

    pub fn replace_passed(&mut self) {
        let replaces = self.settings.replaces && self.recorder.is_on && !self.record_audio && !self.is_waiting() && !self.is_counting();
        let now = self.pattern_tick().filter(|_| replaces);
        let last = std::mem::replace(&mut self.recorder.passed, now);
        let (Some(now), Some(channel)) = (now, self.channel) else { return };
        let last = last.unwrap_or(if now < TICKS_PER_STEP as f64 { 0.0 } else { now });
        let gone = |start: Tick| {
            let start = start as f64;
            if now >= last { start >= last && start < now } else { start >= last || start < now }
        };
        let is_old = |note: &Note| gone(note.start) && !self.recorder.fresh.contains(&(channel, note.start, note.key));
        let kept: Vec<Note> = self.current_pattern().notes_of(channel).iter().filter(|n| !is_old(n)).copied().collect();
        if kept.len() < self.current_pattern().notes_of(channel).len() {
            let pattern = self.pattern;
            self.drag_edit("recording", "Record notes", |p| p.set_notes(pattern, channel, kept));
        }
    }

    pub fn send_recording(&mut self) {
        self.controller.send(Command::Record(self.record));
        self.controller.send(Command::PlayOn(self.plays_on()));
    }

    pub fn watch_keyboards(&mut self) {
        let count = self.controller.shared.midi.load(Relaxed);
        if self.midi_seen.0 != count {
            self.midi_seen = (count, Some(std::time::Instant::now()));
        }
        let keys = self.controller.shared.pressed_keys();
        let last = std::mem::replace(&mut self.pressed_keys, PressedKeys(keys)).0;
        let clicked = self.notes.sounding.map_or(0, |s| 1 << s.1);
        let new = keys & !last & !clicked;
        if new != 0 && self.shows(Dock::Notes) {
            self.show_keys(keys, new);
        }
    }

    pub fn hears_midi(&self) -> bool {
        self.midi_seen.1.is_some_and(|at| at.elapsed() < LIT)
    }

    pub fn keyboard_light(&self) -> Element<'_, Message> {
        let c = colors();
        let color = if self.hears_midi() { c.accent } else { c.line };
        let light = row![dot(color), label(self.keyboards.join(", "), SMALL, c.muted)].spacing(6).align_y(Alignment::Center);
        tip(light, "Lights up when a note or a control arrives over MIDI")
    }

    fn recording_state(&self) -> String {
        if !self.is_playing() {
            return "Press play to record".into();
        }
        if self.is_waiting() {
            return "Waiting for the first note".into();
        }
        if self.is_counting() {
            return "Counting in".into();
        }
        match self.recorder.count + self.recorder.take.open().len() {
            1 => "Recording: 1 note".into(),
            count => format!("Recording: {count} notes"),
        }
    }

    pub fn record_strip(&self) -> Element<'_, Message> {
        let c = colors();
        let s = &self.settings;
        let act = Message::Settings;
        let named = |name: &'static str, content: Element<'static, Message>| {
            row![label(name, SMALL, c.muted), content].spacing(6).align_y(Alignment::Center)
        };
        let tick_box = |on: bool, name: &'static str, message: fn(bool) -> SettingsAct| {
            checkbox(on).label(name).on_toggle(move |on| act(message(on))).size(15).text_size(SMALL).spacing(6)
        };
        let channels: Vec<ChannelName> = self.project().channels.iter().map(|c| ChannelName(c.id, c.name.clone())).collect();
        let current = channels.iter().find(|n| Some(n.0) == self.channel).cloned();
        let into = row![
            label("Into", SMALL, c.muted),
            label(&self.current_pattern().name, SMALL, c.text),
            choose(channels, current, 130, |n| Message::Channel(n.0)),
        ]
        .spacing(6);
        let place = if self.song_mode {
            "Where the pattern lies in the song the notes go into it. Elsewhere they make a new pattern and its clip"
        } else {
            "The selected pattern and the selected channel"
        };
        let end = (!self.song_mode).then(|| {
            let end = choose(AtEnd::ALL, Some(s.at_end), 170, move |end| act(SettingsAct::AtEnd(end)));
            tip(named("At the end of the pattern", end), "Going on makes the pattern longer until you stop")
        });
        let begin = choose(Begins::ALL, Some(s.begins), 150, move |begins| act(SettingsAct::Begins(begins)));
        let grid = tick_box(s.lines_up, "Line up with the grid", SettingsAct::LinesUp);
        let write = text_button("Keep what was just played", Look::Raised, (!self.played.is_empty()).then_some(Message::WritePlayed));
        let strip = row![
            row![dot(c.danger), label(self.recording_state(), SMALL, c.text)].spacing(6).align_y(Alignment::Center),
            tip(into.align_y(Alignment::Center), place),
            named("Start", begin),
        ]
        .extend(end)
        .push(tip(grid, format!("The grid of the Notes page: {}. Without it the notes stay as they were played", self.notes.snap)))
        .push(tip(tick_box(s.replaces, "Replace old notes", SettingsAct::Replaces), "Notes of the channel that the playhead passes are taken away"))
        .push(tip(write, "Write the last notes into a new pattern, also when nothing was recording (Ctrl+L)"))
        .extend(self.keyboards.is_empty().then(|| label("No MIDI keyboard is connected", SMALL, c.warm).into()))
        .spacing(16)
        .align_y(Alignment::Center);
        let strip = strip.wrap().vertical_spacing(6);
        container(strip).padding([5, 12]).width(Length::Fill).style(theme::panel).into()
    }

    pub fn write_played(&mut self) {
        let project = self.project();
        let Some(phrase) = self.played.last_phrase(project.bpm) else {
            return self.toast("Nothing has been played yet");
        };
        let bar = project.meter.ticks_per_bar();
        let from = phrase.place.map_or(0, |tick| tick.round() as Tick % bar.max(1));
        let end = phrase.notes.iter().map(|(_, n)| from + n.start + 1).max().unwrap_or(1);
        let steps = (end.div_ceil(bar) * bar).div_ceil(TICKS_PER_STEP).min(MAX_STEPS as Tick) as usize;
        let mut new = None;
        self.edit("Write what was played", |p| {
            let id = p.add_pattern();
            new = Some(id);
            if let Some(pattern) = p.pattern_mut(id) {
                (pattern.name, pattern.steps) = ("Played".into(), steps);
            }
            let mut parts: BTreeMap<ChannelId, Vec<Note>> = Default::default();
            for (channel, note) in phrase.notes.iter().filter(|(id, _)| p.channel(*id).is_some()) {
                parts.entry(*channel).or_default().push(Note { start: from + note.start, ..*note });
            }
            let limit = steps as Tick * TICKS_PER_STEP;
            for (channel, notes) in parts {
                p.set_notes(id, channel, notes.into_iter().filter(|n| n.start < limit).collect());
            }
        });
        if let Some(id) = new {
            self.choose_pattern(id);
            self.toast("Wrote what was played into a new pattern");
        }
    }
}
