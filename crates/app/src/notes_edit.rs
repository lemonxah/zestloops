use zestloops_model::note_tools::{self, NoteTool, Scale, ToolContext};
use zestloops_model::{Note, Tick};

use crate::app::{App, Focus};
use crate::message::{Dock, NotesAct};
use crate::notes::{KEYS_WIDTH, snapped};

const AROUND: f32 = 160.0;
const TOOLS: f32 = 34.0;
const EFFECTS: f32 = 41.0;

fn quantised(note: Note, grid: Tick) -> Note {
    let start = ((note.start as f64 / grid as f64).round() * grid as f64) as Tick;
    Note { start, ..note }
}

fn varied(note: Note, seed: u64) -> Note {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ ((note.start as u64) << 8 | note.key as u64);
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % 2001) as f32 / 1000.0 - 1.0
    };
    next();
    let start = (note.start as i64 + (next() * 14.0) as i64).max(0) as Tick;
    Note { start, velocity: (note.velocity + next() * 0.08).clamp(0.05, 1.0), ..note }
}

impl App {
    pub fn current_notes(&self) -> Vec<(Note, bool)> {
        let Some(channel) = self.channel else { return Vec::new() };
        let notes = self.current_pattern().notes_of(channel);
        notes.iter().map(|n| (*n, self.notes.selected.contains(&(n.start, n.key)))).collect()
    }

    pub fn put_notes(&mut self, notes: Vec<(Note, bool)>, label: &str, gesture: bool) {
        let Some(channel) = self.channel else { return };
        self.notes.selected = notes.iter().filter(|n| n.1).map(|n| (n.0.start, n.0.key)).collect();
        let pattern = self.pattern;
        let mut new: Vec<Note> = notes.into_iter().map(|n| n.0).collect();
        new.sort_by_key(|n| (n.start, n.key));
        if new == self.current_pattern().notes_of(channel) {
            return;
        }
        if gesture {
            self.drag_edit("notes", label, |p| p.set_notes(pattern, channel, new));
        } else {
            self.edit(label, |p| p.set_notes(pattern, channel, new));
        }
    }

    fn change_selected(&mut self, label: &str, change: impl Fn(Note) -> Note) {
        let mut notes = self.current_notes();
        let all = !notes.iter().any(|n| n.1);
        for (note, on) in &mut notes {
            if *on || all {
                *note = change(*note);
            }
        }
        self.put_notes(notes, label, false);
    }

    fn apply_tool(&mut self, tool: NoteTool) {
        if tool == NoteTool::IntoScale && self.notes.note_scale == Scale::Any {
            return self.error("Choose a scale first");
        }
        let notes = self.current_notes();
        let any = notes.iter().any(|n| n.1);
        let (picked, rest): (Vec<_>, Vec<_>) = notes.into_iter().partition(|n| n.1 || !any);
        let picked: Vec<Note> = picked.into_iter().map(|n| n.0).collect();
        let context = ToolContext {
            grid: self.notes.snap.ticks(self.project().meter),
            end: self.current_pattern().length(),
            root: self.notes.root,
            scale: self.notes.note_scale,
        };
        let changed = note_tools::apply(tool, &picked, context).into_iter().map(|n| (n, any));
        self.put_notes(changed.chain(rest).collect(), "Change notes", false);
    }

    pub fn audition(&mut self, key: Option<u8>) {
        if let Some((channel, key)) = self.notes.sounding.take() {
            self.controller.note_off(channel, key);
        }
        if let (Some(channel), Some(key)) = (self.channel, key) {
            self.auditions.push((channel, key));
            self.controller.note_on(channel, key, 0.8);
            self.notes.sounding = Some((channel, key));
        }
    }

    fn note_rows(&self) -> f32 {
        let width = self.page_width(Dock::Notes);
        let tools = TOOLS * if width < 600.0 { 3.0 } else if width < 900.0 { 2.0 } else { 1.0 };
        let around = AROUND + tools + if self.effects_beside_notes() { EFFECTS } else { 0.0 };
        (self.page_height(Dock::Notes) - around).max(60.0) / self.notes.key_height
    }

    pub fn show_keys(&mut self, pressed: u128, new: u128) {
        let rows = self.note_rows().floor();
        let ends = |keys: u128| (keys.trailing_zeros() as f32, 127.0 - keys.leading_zeros() as f32);
        let whole = ends(pressed);
        let (low, high) = if whole.1 - whole.0 < rows { whole } else { ends(new) };
        if high > self.notes.top || low < self.notes.top - rows + 1.0 {
            let spare = (rows - (high - low + 1.0)).max(0.0);
            self.notes.top = (high + (spare / 2.0).floor()).clamp(rows.min(127.0), 127.0);
        }
    }

    pub fn follow_recording_place(&mut self) {
        let Some(now) = self.pattern_tick() else { return };
        let seen = ((self.page_width(Dock::Notes) - KEYS_WIDTH) / self.notes.scale) as f64;
        if now > self.notes.from + seen * 0.95 || now < self.notes.from {
            self.notes.from = (now - seen * 0.05).max(0.0);
        }
    }

    pub fn show_notes(&mut self) {
        let keys = self.current_notes().into_iter().map(|n| n.0.key);
        let rows = self.note_rows();
        if let (Some(low), Some(high)) = (keys.clone().min(), keys.max()) {
            let middle = (low as f32 + high as f32) / 2.0;
            self.notes.top = (middle + rows / 2.0).round().clamp(rows.min(127.0), 127.0);
        } else {
            self.notes.top = (60.0 + rows / 2.0).round().clamp(rows.min(127.0), 127.0);
        }
        self.notes.from = 0.0;
        self.notes.shown = Some((self.pattern, self.channel));
    }

    fn look_at_notes(&mut self, from: f64, top: f32) {
        self.notes.from = from.max(0.0);
        self.notes.top = top.clamp(10.0, 127.0);
    }

    fn show_notes_at(&mut self, at: Tick) {
        let from = self.notes.from;
        self.show_notes();
        self.notes.from = if at as f64 >= from { from } else { at as f64 };
    }

    fn paste_at(&mut self, notes: Vec<Note>, at: Tick, label: &str) {
        let Some(first) = notes.iter().map(|n| n.start).min() else { return };
        let mut all: Vec<_> = self.current_notes().into_iter().map(|n| (n.0, false)).collect();
        all.extend(notes.into_iter().map(|n| (Note { start: n.start - first + at, ..n }, true)));
        self.put_notes(all, label, false);
    }

    fn selected_notes(&self) -> Vec<Note> {
        self.current_notes().into_iter().filter(|n| n.1).map(|n| n.0).collect()
    }

    pub fn notes_act(&mut self, act: NotesAct) {
        if !matches!(act, NotesAct::Scroll { .. } | NotesAct::Look { .. } | NotesAct::ScrollTo(_) | NotesAct::Zoom { .. }) {
            self.focus = Focus::Notes;
        }
        let meter = self.project().meter;
        match act {
            NotesAct::Put(notes) => {
                let old = self.selected_notes();
                let new: Vec<Note> = notes.iter().filter(|n| n.1).map(|n| n.0).collect();
                let lead = new.iter().find(|n| !old.iter().any(|o| o.key == n.key)).copied();
                let started = lead.or_else(|| new.first().filter(|_| old.is_empty()).copied());
                let count = notes.len();
                if new.len() == 1 && count >= self.current_notes().len() {
                    self.notes.length = new[0].length;
                }
                self.put_notes(notes, "Edit notes", true);
                if let Some(note) = started.filter(|_| !self.is_playing() && new.len() <= 8) {
                    self.audition(Some(note.key));
                }
            }
            NotesAct::Done => {
                self.history.end_gesture();
                self.audition(None);
            }
            NotesAct::Audition(key) => self.audition(key),
            NotesAct::Scroll { ticks, keys } => {
                self.look_at_notes(self.notes.from + ticks, self.notes.top + keys);
            }
            NotesAct::Look { from, top } => self.look_at_notes(from, top),
            NotesAct::ScrollTo(from) => self.notes.from = from.max(0.0),
            NotesAct::Zoom { factor, tick } => {
                let old = self.notes.scale;
                self.notes.scale = (old * factor).clamp(0.01, 2.0);
                let ratio = (old / self.notes.scale) as f64;
                self.notes.from = (tick - (tick - self.notes.from) * ratio).max(0.0);
            }
            NotesAct::Snap(snap) => self.notes.snap = snap,
            NotesAct::Tool(tool) => self.notes.tool = tool,
            NotesAct::Chord(chord) => self.notes.chord = chord,
            NotesAct::Ghosts => self.notes.ghosts = !self.notes.ghosts,
            NotesAct::Effects => self.notes.effects = Some(!self.effects_beside_notes()),
            NotesAct::Slide if self.selected_notes().is_empty() => self.notes.slide = !self.notes.slide,
            NotesAct::Slide => self.apply_tool(NoteTool::Slide),
            NotesAct::Length(length) => self.notes.length = length,
            NotesAct::Quantise => {
                let grid = self.notes.snap.ticks(meter);
                self.change_selected("Quantise", |n| quantised(n, grid));
            }
            NotesAct::Humanise => {
                let seed = self.history.revision() + 1;
                self.change_selected("Humanise", |n| varied(n, seed));
            }
            NotesAct::Root(root) => self.notes.root = root,
            NotesAct::Scale(scale) => self.notes.note_scale = scale,
            NotesAct::Switch(channel, notes) => {
                self.channel = Some(channel);
                self.notes.shown = Some((self.pattern, self.channel));
                self.notes_act(NotesAct::Put(notes));
            }
            NotesAct::Progression(text) => {
                let bar = meter.ticks_per_bar();
                let taken = self.current_notes().iter().map(|n| n.0.end()).max().unwrap_or(0);
                let at = self.pattern_tick().filter(|t| *t > 0.0 || taken == 0).map_or(taken.div_ceil(bar) * bar, |t| snapped(t, bar));
                let notes = zestloops_model::chords::progression(text, self.notes.root, at, bar);
                self.paste_at(notes, at, "Add chords");
                self.show_notes_at(at);
            }
            NotesAct::Property(property) => self.notes.property = property,
            NotesAct::NextProperty => self.notes.property = self.notes.property.next().unwrap_or_default(),
            NotesAct::Apply(tool) => self.apply_tool(tool),
            NotesAct::Transpose(by) => {
                let fits = self.current_notes().iter().all(|(n, _)| (0..128).contains(&(n.key as i32 + by)));
                if fits {
                    self.change_selected("Transpose", |n| Note { key: (n.key as i32 + by) as u8, ..n });
                }
            }
            NotesAct::SelectAll => {
                self.notes.selected = self.current_notes().iter().map(|n| (n.0.start, n.0.key)).collect();
            }
            NotesAct::Delete => {
                let notes: Vec<_> = self.current_notes().into_iter().filter(|n| !n.1).collect();
                self.put_notes(notes, "Delete notes", false);
            }
            NotesAct::Copy => self.notes.clipboard = self.selected_notes(),
            NotesAct::Cut => {
                self.notes.clipboard = self.selected_notes();
                self.notes_act(NotesAct::Delete);
            }
            NotesAct::Paste => {
                let at = snapped(self.pattern_tick().unwrap_or(0.0), self.notes.snap.ticks(meter));
                self.paste_at(self.notes.clipboard.clone(), at, "Paste notes");
            }
            NotesAct::Duplicate => {
                let mut notes = self.selected_notes();
                if notes.is_empty() {
                    notes = self.current_notes().into_iter().map(|n| n.0).collect();
                }
                let Some(end) = notes.iter().map(Note::end).max() else { return };
                let first = notes.iter().map(|n| n.start).min().unwrap_or(0);
                let beat = meter.ticks_per_beat();
                let at = first + (end - first).div_ceil(beat) * beat;
                self.paste_at(notes, at, "Duplicate notes");
            }
        }
    }
}
