use std::collections::HashSet;

use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{column, container, row, space};
use iced::{Alignment, Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, keyboard, mouse};
use zestloops_model::chords::chord_name;
use zestloops_model::note_tools::{Property, ROOTS, Scale};
use zestloops_model::{ChannelId, Meter, MeterMap, Note, PatternId, Tick};

use crate::app::App;
use crate::kit::{SMALL, choose, draw_text, icon_button, label, letter, line, menu_button, Place, rounded, scroll_lines};
use crate::layer::{Layers, fingerprint};
use crate::message::{Chord, Dock, Message, NotesAct, Popup, Snap, Tool};
use crate::scroll_bar::ScrollBar;
use crate::theme::{self, Look, colors, fade, mix, rgb};

pub const KEYS_WIDTH: f32 = 64.0;
pub const RULER: f32 = 22.0;
pub const VELOCITY: f32 = 76.0;
const EDGE: f32 = 7.0;
pub const PULL: f32 = 9.0;
const BLACK: [bool; 12] = [false, true, false, true, false, false, true, false, true, false, true, false];
const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

pub type Key = (Tick, u8);

#[derive(Debug, Clone)]
pub struct NotesView {
    pub from: f64,
    pub scale: f32,
    pub top: f32,
    pub key_height: f32,
    pub snap: Snap,
    pub tool: Tool,
    pub chord: Chord,
    pub ghosts: bool,
    pub effects: Option<bool>,
    pub length: Tick,
    pub selected: HashSet<Key>,
    pub clipboard: Vec<Note>,
    pub sounding: Option<(ChannelId, u8)>,
    pub shown: Option<(PatternId, Option<ChannelId>)>,
    pub root: u8,
    pub note_scale: Scale,
    pub property: Property,
    pub slide: bool,
}

impl Default for NotesView {
    fn default() -> Self {
        Self {
            from: 0.0,
            scale: 0.12,
            top: 78.0,
            key_height: 15.0,
            snap: Snap::Step,
            tool: Tool::Draw,
            chord: Chord::Single,
            ghosts: true,
            effects: None,
            length: 240,
            selected: HashSet::new(),
            clipboard: Vec::new(),
            sounding: None,
            shown: None,
            root: 0,
            note_scale: Scale::Any,
            property: Property::Velocity,
            slide: false,
        }
    }
}

pub fn key_name(key: u8) -> String {
    format!("{}{}", NAMES[key as usize % 12], key as i32 / 12 - 1)
}

pub fn is_black(key: u8) -> bool {
    BLACK[key as usize % 12]
}

pub struct Roll {
    pub notes: Vec<(Note, bool)>,
    pub held: Vec<Note>,
    pub ghosts: Vec<(Note, Color, ChannelId)>,
    pub named: Option<String>,
    pub edges: bool,
    pub from: f64,
    pub scale: f32,
    pub top: f32,
    pub key_height: f32,
    pub grid: Tick,
    pub tool: Tool,
    pub chord: Chord,
    pub length: Tick,
    pub end: Tick,
    pub meter: Meter,
    pub playhead: Option<f64>,
    pub color: Color,
    pub sounding: Option<u8>,
    pub pressed: u128,
    pub root: u8,
    pub note_scale: Scale,
    pub names: std::collections::BTreeMap<u8, String>,
    pub property: Property,
    pub slide: bool,
    pub revision: u64,
}

#[derive(Debug, Clone, Default)]
enum Drag {
    #[default]
    None,
    Move { tick: f64, key: i32, notes: Vec<(Note, bool)>, anchor: Tick },
    Resize { tick: f64, notes: Vec<(Note, bool)>, anchor: Note },
    Band { from: Point, to: Point, keep: Vec<bool> },
    Erase(Point),
    Velocity(Point),
    Key(u8),
    Pan { tick: f64, key: f32 },
    Seek,
}

#[derive(Default)]
pub struct RollState {
    drag: Drag,
    modifiers: keyboard::Modifiers,
    layers: Layers,
}

pub fn snapped(tick: f64, grid: Tick) -> Tick {
    ((tick.max(0.0) / grid as f64).floor() * grid as f64) as Tick
}

pub fn pulled(tick: f64, edges: impl Iterator<Item = Tick>, reach: f64) -> Option<Tick> {
    let far = |edge: &Tick| (*edge as f64 - tick).abs();
    edges.filter(|e| far(e) <= reach).min_by(|a, b| far(a).total_cmp(&far(b)))
}

fn nearest(tick: f64, grid: Tick) -> i64 {
    ((tick / grid as f64).round() * grid as f64) as i64
}

impl Roll {
    fn x(&self, tick: f64) -> f32 {
        KEYS_WIDTH + ((tick - self.from) * self.scale as f64) as f32
    }

    fn tick(&self, x: f32) -> f64 {
        self.from + ((x - KEYS_WIDTH) / self.scale) as f64
    }

    fn y(&self, key: i32) -> f32 {
        RULER + (self.top - key as f32) * self.key_height
    }

    fn key(&self, y: f32) -> i32 {
        (self.top - (y - RULER) / self.key_height).ceil() as i32
    }

    fn bounds(&self, note: &Note) -> Rectangle {
        let x = self.x(note.start as f64);
        let width = (note.length as f32 * self.scale).max(3.0);
        Rectangle::new(Point::new(x, self.y(note.key as i32)), Size::new(width, self.key_height))
    }

    fn under(&self, at: Point) -> Option<usize> {
        self.notes.iter().rposition(|(note, _)| self.bounds(note).contains(at))
    }

    fn step(&self, free: bool) -> Tick {
        if free { 1 } else { self.grid }
    }

    fn edge(&self, tick: f64) -> Option<Tick> {
        let own = self.notes.iter().filter(|n| !n.1).map(|n| n.0);
        let all = own.chain(self.ghosts.iter().map(|g| g.0)).flat_map(|n| [n.start, n.end()]);
        pulled(tick, all.chain([0, self.end]), (PULL / self.scale) as f64)
    }

    fn near(&self, tick: f64, grid: Tick) -> i64 {
        if self.edges && grid > 1 {
            return self.edge(tick).map_or(tick.round() as i64, |edge| edge as i64);
        }
        nearest(tick, grid)
    }

    fn before(&self, tick: f64, free: bool) -> Tick {
        let grid = self.step(free);
        self.edge(tick).filter(|_| self.edges && grid > 1).unwrap_or_else(|| snapped(tick, grid))
    }

    fn ghost_under(&self, at: Point) -> Option<usize> {
        self.ghosts.iter().rposition(|(note, ..)| self.bounds(note).contains(at))
    }

    fn take_ghost(&self, state: &mut RollState, index: usize, at: Point) -> NotesAct {
        let (note, _, channel) = self.ghosts[index];
        let own = self.ghosts.iter().enumerate().filter(|(_, g)| g.2 == channel);
        let notes: Vec<_> = own.map(|(i, g)| (g.0, i == index)).collect();
        state.drag = Drag::Move { tick: self.tick(at.x), key: self.key(at.y), notes: notes.clone(), anchor: note.start };
        NotesAct::Switch(channel, notes)
    }

    fn new_notes(&self, at: Point, free: bool) -> Vec<(Note, bool)> {
        let start = self.before(self.tick(at.x), free);
        let root = self.key(at.y);
        let mut notes: Vec<_> = self.notes.iter().map(|(note, _)| (*note, false)).collect();
        for offset in self.chord.keys() {
            let key = root + *offset as i32;
            if (0..128).contains(&key) {
                notes.push((Note { slide: self.slide, ..Note::new(start, self.length.max(1), key as u8) }, true));
            }
        }
        notes
    }

    fn press(&self, state: &mut RollState, at: Point, size: Size) -> Option<NotesAct> {
        if at.y < RULER && at.x > KEYS_WIDTH {
            state.drag = Drag::Seek;
            return None;
        }
        if at.y > size.height - VELOCITY && at.x < KEYS_WIDTH {
            return Some(NotesAct::NextProperty);
        }
        if at.y > size.height - VELOCITY {
            state.drag = Drag::Velocity(at);
            return self.set_velocity(at, at, size);
        }
        if at.x < KEYS_WIDTH {
            let key = self.key(at.y).clamp(0, 127) as u8;
            state.drag = Drag::Key(key);
            return Some(NotesAct::Audition(Some(key)));
        }
        if self.tool == Tool::Hand {
            state.drag = self.hold(at);
            return None;
        }
        let hit = self.under(at);
        if self.tool == Tool::Cut {
            return hit.and_then(|index| self.cut(index, at, state.modifiers.alt()));
        }
        if let Some(index) = hit {
            let (note, was_selected) = self.notes[index];
            let add = state.modifiers.shift();
            let notes: Vec<_> = self
                .notes
                .iter()
                .enumerate()
                .map(|(i, (note, on))| (*note, i == index || (*on && (was_selected || add))))
                .collect();
            let bounds = self.bounds(&note);
            let edge = at.x > bounds.x + bounds.width - EDGE.min(bounds.width / 3.0);
            state.drag = if edge {
                Drag::Resize { tick: self.tick(at.x), notes: notes.clone(), anchor: note }
            } else {
                Drag::Move { tick: self.tick(at.x), key: self.key(at.y), notes: notes.clone(), anchor: note.start }
            };
            return Some(NotesAct::Put(notes));
        }
        if let Some(ghost) = self.ghost_under(at).filter(|_| self.tool == Tool::Select) {
            return Some(self.take_ghost(state, ghost, at));
        }
        if self.tool == Tool::Select || state.modifiers.command() {
            let keep = self.notes.iter().map(|n| n.1 && state.modifiers.shift()).collect();
            state.drag = Drag::Band { from: at, to: at, keep };
            return Some(self.in_band(at, at, &[]));
        }
        let free = state.modifiers.alt();
        let notes = self.new_notes(at, free);
        let start = self.before(self.tick(at.x), free);
        state.drag = Drag::Move { tick: self.tick(at.x), key: self.key(at.y), notes: notes.clone(), anchor: start };
        Some(NotesAct::Put(notes))
    }

    fn hold(&self, at: Point) -> Drag {
        Drag::Pan { tick: self.tick(at.x), key: self.top - (at.y - RULER) / self.key_height }
    }

    fn cut(&self, index: usize, at: Point, free: bool) -> Option<NotesAct> {
        let cut = self.near(self.tick(at.x), self.step(free)).max(0) as Tick;
        let mut notes: Vec<_> = self.notes.iter().map(|n| (n.0, false)).collect();
        let note = notes[index].0;
        if cut <= note.start || cut >= note.end() {
            return None;
        }
        notes[index].0.length = cut - note.start;
        notes.push((Note { start: cut, length: note.end() - cut, ..note }, true));
        Some(NotesAct::Put(notes))
    }

    fn in_band(&self, a: Point, b: Point, keep: &[bool]) -> NotesAct {
        let band = Rectangle::new(
            Point::new(a.x.min(b.x), a.y.min(b.y)),
            Size::new((a.x - b.x).abs().max(1.0), (a.y - b.y).abs().max(1.0)),
        );
        let inside = |(i, (note, _)): (usize, &(Note, bool))| {
            (*note, keep.get(i).copied().unwrap_or(false) || self.bounds(note).intersects(&band))
        };
        NotesAct::Put(self.notes.iter().enumerate().map(inside).collect())
    }

    fn set_velocity(&self, from: Point, at: Point, size: Size) -> Option<NotesAct> {
        let level = |y: f32| ((size.height - 6.0 - y) / (VELOCITY - 14.0)).clamp(0.0, 1.0);
        let (a, b) = if from.x <= at.x { (from, at) } else { (at, from) };
        let any = self.notes.iter().any(|n| n.1);
        let reach = (6.0 / self.scale as f64).max(self.grid as f64 / 4.0);
        let (first, last) = (self.tick(a.x), self.tick(b.x));
        let mut touched = false;
        let change = |(note, on): &(Note, bool)| {
            let start = note.start as f64;
            if start > first - reach * 2.0 && start < last + reach && (*on || !any) {
                touched = true;
                let part = if last > first { ((start - first) / (last - first)).clamp(0.0, 1.0) as f32 } else { 1.0 };
                let value = if last > first { level(a.y + (b.y - a.y) * part) } else { level(at.y) };
                let mut note = *note;
                self.property.set(&mut note, value);
                return (note, *on);
            }
            (*note, *on)
        };
        let notes: Vec<_> = self.notes.iter().map(change).collect();
        touched.then_some(NotesAct::Put(notes))
    }

    fn drag(&self, state: &mut RollState, at: Point, size: Size) -> Option<NotesAct> {
        let grid = self.step(state.modifiers.alt());
        match &mut state.drag {
            Drag::None | Drag::Seek => None,
            Drag::Move { tick, key, notes, anchor } => {
                let moved = self.near(*anchor as f64 + self.tick(at.x) - *tick, grid) - *anchor as i64;
                let up = self.key(at.y) - *key;
                let picked = || notes.iter().filter(|n| n.1).map(|n| n.0);
                let first = picked().map(|n| n.start as i64).min().unwrap_or(0);
                let (low, high) = (picked().map(|n| n.key).min()? as i32, picked().map(|n| n.key).max()? as i32);
                let (moved, up) = (moved.max(-first), up.clamp(-low, 127 - high));
                let change = |(note, on): &(Note, bool)| {
                    if !*on {
                        return (*note, false);
                    }
                    (Note { start: (note.start as i64 + moved) as Tick, key: (note.key as i32 + up) as u8, ..*note }, true)
                };
                let new: Vec<_> = notes.iter().map(change).collect();
                (new != self.notes).then_some(NotesAct::Put(new))
            }
            Drag::Resize { tick, notes, anchor } => {
                let end = self.near(anchor.end() as f64 + self.tick(at.x) - *tick, grid);
                let longer = end - anchor.end() as i64;
                let change = |(note, on): &(Note, bool)| {
                    if !*on {
                        return (*note, false);
                    }
                    let length = (note.length as i64 + longer).max(grid.min(note.length) as i64).max(1);
                    (Note { length: length as Tick, ..*note }, true)
                };
                let new: Vec<_> = notes.iter().map(change).collect();
                (new != self.notes).then_some(NotesAct::Put(new))
            }
            Drag::Band { from, to, keep } => {
                *to = at;
                let (from, keep) = (*from, keep.clone());
                Some(self.in_band(from, at, &keep))
            }
            Drag::Erase(last) => {
                let from = std::mem::replace(last, at);
                self.erase(from, at)
            }
            Drag::Velocity(last) => {
                let from = std::mem::replace(last, at);
                self.set_velocity(from, at, size)
            }
            Drag::Key(last) => {
                let key = self.key(at.y).clamp(0, 127) as u8;
                (std::mem::replace(last, key) != key).then_some(NotesAct::Audition(Some(key)))
            }
            Drag::Pan { tick, key } => {
                let top = *key + (at.y - RULER) / self.key_height;
                Some(NotesAct::Look { from: *tick - ((at.x - KEYS_WIDTH) / self.scale) as f64, top })
            }
        }
    }

    fn erase(&self, from: Point, to: Point) -> Option<NotesAct> {
        let steps = (from.distance(to) / 3.0).ceil().max(1.0) as usize;
        let hit = |i: usize| self.under(from + (to - from) * (i as f32 / steps as f32));
        let gone: HashSet<usize> = (0..=steps).filter_map(hit).collect();
        let kept = self.notes.iter().enumerate().filter(|(i, _)| !gone.contains(i)).map(|(_, n)| *n);
        (!gone.is_empty()).then(|| NotesAct::Put(kept.collect()))
    }

    fn key_of(&self) -> u64 {
        let c = colors();
        let selected: Vec<bool> = self.notes.iter().map(|n| n.1).collect();
        let view = (self.from.to_bits(), self.scale.to_bits(), self.top.to_bits(), self.key_height.to_bits());
        let look = (self.root, self.note_scale as u8, self.property);
        let shape = (self.grid, self.end, self.meter.beats, self.meter.unit, self.ghosts.len(), (self.sounding, self.pressed), look, self.named.as_deref());
        let hue = |c: Color| c.into_rgba8();
        fingerprint((self.revision, selected, view, shape, hue(self.color), hue(c.accent), hue(c.canvas)))
    }

    fn draw_grid(&self, frame: &mut Frame, size: Size) {
        let c = colors();
        let bottom = size.height - VELOCITY;
        frame.fill_rectangle(Point::ORIGIN, size, c.inset);
        let (first, last) = (self.key(bottom).max(0), self.key(RULER).min(127));
        for key in first..=last {
            let y = self.y(key);
            let light = if self.note_scale == Scale::Any { !is_black(key as u8) } else { self.note_scale.contains(self.root, key as u8) };
            if light {
                frame.fill_rectangle(Point::new(KEYS_WIDTH, y), Size::new(size.width, self.key_height), fade(c.surface, 0.7));
            }
            let strong = key % 12 == self.root as i32;
            let edge = if strong { c.line } else { fade(c.line_soft, 0.7) };
            line(frame, Point::new(KEYS_WIDTH, y + self.key_height), Point::new(size.width, y + self.key_height), edge, 1.0);
        }
        let (bar, beat) = (self.meter.ticks_per_bar(), self.meter.ticks_per_beat());
        let mut grid = self.grid.max(30);
        while grid as f32 * self.scale < 7.0 {
            grid *= 2;
        }
        let mut each = |every: Tick, color: Color| {
            if every as f32 * self.scale < 5.0 {
                return;
            }
            let mut tick = snapped(self.from, every);
            while self.x(tick as f64) < size.width {
                let x = self.x(tick as f64);
                if x >= KEYS_WIDTH {
                    line(frame, Point::new(x, RULER), Point::new(x, size.height), color, 1.0);
                }
                tick += every;
            }
        };
        each(grid, fade(c.line_soft, 0.8));
        each(beat, fade(c.line, 0.7));
        each(bar, c.line);
        let end = self.x(self.end as f64).max(KEYS_WIDTH);
        if end < size.width {
            frame.fill_rectangle(Point::new(end, RULER), Size::new(size.width - end, size.height), fade(c.canvas, 0.6));
        }
    }

    fn draw_notes(&self, frame: &mut Frame, size: Size) {
        let c = colors();
        let bottom = size.height - VELOCITY;
        let visible = |b: &Rectangle| b.x + b.width > KEYS_WIDTH && b.x < size.width && b.y + b.height > RULER && b.y < bottom;
        let area = Rectangle::new(Point::new(KEYS_WIDTH, RULER), Size::new(size.width - KEYS_WIDTH, bottom - RULER));
        frame.with_clip(area, |frame| {
            for (note, color, _) in &self.ghosts {
                let b = self.bounds(note);
                if visible(&b) {
                    rounded(frame, Point::new(b.x, b.y + 1.0), Size::new(b.width - 1.0, b.height - 2.0), 3.0, fade(*color, 0.22));
                }
            }
            for (note, on) in &self.notes {
                let b = self.bounds(note);
                if !visible(&b) {
                    continue;
                }
                let base = if *on { mix(self.color, c.text, 0.55) } else { self.color };
                let color = if note.mute { mix(c.inset, c.muted, 0.35) } else { mix(c.inset, base, 0.45 + 0.55 * note.velocity) };
                rounded(frame, Point::new(b.x, b.y + 1.0), Size::new(b.width - 1.0, b.height - 2.0), 3.0, color);
                if *on {
                    let path = Path::rounded_rectangle(Point::new(b.x + 0.5, b.y + 1.5), Size::new(b.width - 2.0, b.height - 3.0), 3.0.into());
                    frame.stroke(&path, Stroke::default().with_color(c.text).with_width(1.0));
                }
                let mark = if note.slide { b.height - 6.0 } else { 0.0 };
                if note.slide {
                    let shape = Path::new(|p| {
                        p.move_to(Point::new(b.x + 3.0, b.y + b.height - 3.0));
                        p.line_to(Point::new(b.x + 3.0 + mark, b.y + 3.0));
                        p.line_to(Point::new(b.x + 3.0 + mark, b.y + b.height - 3.0));
                        p.close();
                    });
                    frame.fill(&shape, theme::readable_on(color));
                }
                if b.width > 30.0 + mark && b.height >= 13.0 {
                    let at = Point::new(b.x + 4.0 + mark, b.y + b.height / 2.0);
                    draw_text(frame, key_name(note.key), at, 10.0, theme::readable_on(color), Place::Left);
                }
            }
        });
    }

    fn draw_velocities(&self, frame: &mut Frame, size: Size) {
        let c = colors();
        let top = size.height - VELOCITY;
        frame.fill_rectangle(Point::new(KEYS_WIDTH, top), Size::new(size.width, VELOCITY), fade(c.panel, 0.85));
        line(frame, Point::new(0.0, top), Point::new(size.width, top), c.line, 1.0);
        for (note, on) in &self.notes {
            let x = self.x(note.start as f64);
            if x < KEYS_WIDTH - 2.0 || x > size.width {
                continue;
            }
            let color = if *on { mix(self.color, c.text, 0.55) } else { self.color };
            let y = |unit: f32| size.height - 6.0 - unit * (VELOCITY - 14.0);
            let (value, centre) = (y(self.property.get(note)), y(self.property.centre()));
            frame.fill_rectangle(Point::new(x, value.min(centre)), Size::new(3.0, (value - centre).abs()), color);
            frame.fill(&Path::circle(Point::new(x + 1.5, value), 4.0), color);
        }
    }

    fn draw_keys(&self, frame: &mut Frame, size: Size) {
        let c = colors();
        let bottom = size.height - VELOCITY;
        let area = Rectangle::new(Point::new(0.0, RULER), Size::new(KEYS_WIDTH, bottom - RULER));
        frame.with_clip(area, |frame| {
            let (white, black) = (rgb(0xe6e8ec), rgb(0x22252b));
            for key in self.key(bottom).max(0)..=self.key(RULER).min(127) {
                let y = self.y(key);
                let held = self.sounding == Some(key as u8) || self.pressed >> key & 1 == 1;
                frame.fill_rectangle(Point::new(0.0, y), Size::new(KEYS_WIDTH - 1.0, self.key_height), white);
                if is_black(key as u8) {
                    let color = if held { c.accent } else { black };
                    frame.fill_rectangle(Point::new(0.0, y), Size::new(KEYS_WIDTH * 0.6, self.key_height), color);
                    let middle = y + self.key_height / 2.0;
                    if !held {
                        line(frame, Point::new(KEYS_WIDTH * 0.6, middle), Point::new(KEYS_WIDTH, middle), rgb(0xa9adb5), 1.0);
                    }
                } else if held {
                    frame.fill_rectangle(Point::new(0.0, y), Size::new(KEYS_WIDTH - 1.0, self.key_height), c.accent);
                }
                if matches!(key % 12, 0 | 5) {
                    line(frame, Point::new(0.0, y + self.key_height), Point::new(KEYS_WIDTH, y + self.key_height), rgb(0xa9adb5), 1.0);
                }
                if let Some(name) = self.names.get(&(key as u8)) {
                    let short: String = name.chars().take(11).collect();
                    frame.fill_rectangle(Point::new(0.0, y + 0.5), Size::new(KEYS_WIDTH - 1.0, self.key_height - 1.0), if held { c.accent } else { c.raised });
                    draw_text(frame, short, Point::new(5.0, y + self.key_height / 2.0), 10.0, if held { black } else { c.text }, Place::Left);
                } else if key % 12 == 0 || held {
                    let at = Point::new(KEYS_WIDTH - 6.0, y + self.key_height / 2.0);
                    draw_text(frame, key_name(key as u8), at, 10.0, black, Place::Right);
                }
            }
        });
    }
}

pub fn draw_ruler(frame: &mut Frame, area: Rectangle, meters: &MeterMap, from: f64, scale: f32, covered: &[Rectangle]) {
    let c = colors();
    frame.fill_rectangle(area.position(), area.size(), c.panel);
    let to = from + (area.width / scale) as f64;
    for (tick, number, meter) in meters.bars(from, to) {
        let mut every = 1;
        while (meter.ticks_per_bar() * every) as f32 * scale < 34.0 {
            every *= 2;
        }
        let begins = meters.at(tick as f64);
        let changed = begins.tick == tick && tick > 0;
        if !(number - begins.bar).is_multiple_of(every) {
            continue;
        }
        let x = area.x + ((tick as f64 - from) * scale as f64) as f32;
        if x >= area.x - 1.0 {
            line(frame, Point::new(x, area.y + area.height * 0.35), Point::new(x, area.y + area.height), c.line, 1.0);
            let color = if changed { c.warm } else { c.muted };
            let name = if changed { format!("{}  {}/{}", number + 1, meter.beats, meter.unit) } else { format!("{}", number + 1) };
            let place = Rectangle::new(Point::new(x + 4.0, area.y), Size::new(name.len() as f32 * 6.5, area.height));
            if !covered.iter().any(|c| c.intersects(&place)) {
                draw_text(frame, name, Point::new(place.x, place.center_y()), 11.0, color, Place::Left);
            }
        }
    }
    line(frame, Point::new(area.x, area.y + area.height), Point::new(area.x + area.width, area.y + area.height), c.line, 1.0);
}

impl canvas::Program<Message> for Roll {
    type State = RollState;

    fn update(
        &self,
        state: &mut RollState,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let send = |act: NotesAct| canvas::Action::publish(Message::Notes(act)).and_capture();
        let size = bounds.size();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let at = cursor.position_in(bounds)?;
                match button {
                    mouse::Button::Left => {
                        let act = self.press(state, at, size);
                        if matches!(state.drag, Drag::Seek) {
                            let tick = self.tick(at.x).max(0.0);
                            return Some(canvas::Action::publish(Message::SeekPattern(tick)).and_capture());
                        }
                        Some(act.map_or_else(canvas::Action::capture, send))
                    }
                    mouse::Button::Right if self.tool != Tool::Hand => {
                        state.drag = Drag::Erase(at);
                        Some(self.erase(at, at).map_or_else(canvas::Action::capture, send))
                    }
                    mouse::Button::Middle | mouse::Button::Right => {
                        state.drag = self.hold(at);
                        Some(canvas::Action::capture())
                    }
                    _ => None,
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if matches!(state.drag, Drag::None) {
                    return None;
                }
                let at = *position - iced::Vector::new(bounds.x, bounds.y);
                Some(self.drag(state, at, size).map_or_else(|| canvas::Action::request_redraw().and_capture(), send))
            }
            Event::Mouse(mouse::Event::ButtonReleased(_)) => {
                if matches!(std::mem::take(&mut state.drag), Drag::None) {
                    return None;
                }
                Some(send(NotesAct::Done))
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = cursor.position_in(bounds)?;
                let (x, y) = scroll_lines(delta);
                let sideways = |lines: f32| NotesAct::Scroll { ticks: -(lines * 60.0 / self.scale) as f64, keys: 0.0 };
                Some(send(if state.modifiers.command() {
                    NotesAct::Zoom { factor: 1.15f32.powf(y), tick: self.tick(at.x) }
                } else if state.modifiers.shift() {
                    sideways(if x == 0.0 { y } else { x })
                } else if x != 0.0 {
                    sideways(x)
                } else {
                    NotesAct::Scroll { ticks: 0.0, keys: y * 2.0 }
                }))
            }
            _ => None,
        }
    }

    fn draw(&self, state: &RollState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let size = bounds.size();
        let sides = |frame: &mut Frame| {
            self.draw_velocities(frame, size);
            frame.fill_rectangle(Point::ORIGIN, Size::new(KEYS_WIDTH, size.height), c.panel);
            draw_text(frame, self.property.name(), Point::new(8.0, size.height - VELOCITY / 2.0), 10.0, c.soft, Place::Left);
            let ruler = Rectangle::new(Point::new(KEYS_WIDTH, 0.0), Size::new(size.width - KEYS_WIDTH, RULER));
            draw_ruler(frame, ruler, &MeterMap::new(self.meter, &[]), self.from, self.scale, &[]);
            if let Some(name) = &self.named {
                draw_text(frame, name.clone(), Point::new(KEYS_WIDTH / 2.0, RULER / 2.0), 11.0, c.accent, Place::Center);
            }
        };
        let steps: [&dyn Fn(&mut Frame); 4] = [
            &|frame| self.draw_grid(frame, size),
            &|frame| self.draw_notes(frame, size),
            &sides,
            &|frame| self.draw_keys(frame, size),
        ];
        let mut drawn = state.layers.draw(self.key_of(), renderer, size, &steps);
        let mut frame = Frame::new(renderer, size);
        let area = Rectangle::new(Point::new(KEYS_WIDTH, RULER), Size::new(size.width - KEYS_WIDTH, size.height - VELOCITY - RULER));
        for b in self.held.iter().filter_map(|note| self.bounds(note).intersection(&area)) {
            rounded(&mut frame, Point::new(b.x, b.y + 1.0), Size::new(b.width, (b.height - 2.0).max(1.0)), 3.0, c.danger);
        }
        if let Some(x) = self.playhead.map(|t| self.x(t)).filter(|x| *x >= KEYS_WIDTH) {
            line(&mut frame, Point::new(x, 0.0), Point::new(x, size.height), c.accent, 1.5);
        }
        if let Drag::Band { from, to, .. } = &state.drag {
            draw_band(&mut frame, *from, *to);
        }
        drawn.push(frame.into_geometry());
        drawn
    }

    fn mouse_interaction(&self, state: &RollState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        match &state.drag {
            Drag::Move { .. } | Drag::Pan { .. } => return mouse::Interaction::Grabbing,
            Drag::Resize { .. } => return mouse::Interaction::ResizingHorizontally,
            _ => {}
        }
        let Some(at) = cursor.position_in(bounds) else { return mouse::Interaction::default() };
        if at.x < KEYS_WIDTH || at.y < RULER {
            return mouse::Interaction::Pointer;
        }
        if at.y > bounds.height - VELOCITY {
            return mouse::Interaction::ResizingVertically;
        }
        if self.tool == Tool::Hand {
            return mouse::Interaction::Grab;
        }
        match self.under(at) {
            Some(index) if self.tool != Tool::Cut => {
                let b = self.bounds(&self.notes[index].0);
                if at.x > b.x + b.width - EDGE.min(b.width / 3.0) {
                    mouse::Interaction::ResizingHorizontally
                } else {
                    mouse::Interaction::Grab
                }
            }
            _ => mouse::Interaction::Crosshair,
        }
    }
}

pub fn draw_band(frame: &mut Frame, from: Point, to: Point) {
    let c = colors();
    let at = Point::new(from.x.min(to.x), from.y.min(to.y));
    let size = Size::new((from.x - to.x).abs(), (from.y - to.y).abs());
    frame.fill_rectangle(at, size, fade(c.accent, 0.14));
    frame.stroke_rectangle(at, size, Stroke::default().with_color(c.accent).with_width(1.0));
}

fn named<'a>(name: &'a str, choice: Element<'a, Message>) -> Element<'a, Message> {
    row![label(name, SMALL, colors().muted), choice].spacing(6).align_y(Alignment::Center).into()
}

impl App {
    pub fn pattern_tick(&self) -> Option<f64> {
        if !self.is_playing() {
            return (!self.song_mode).then(|| self.tick());
        }
        if !self.song_mode {
            return Some(self.tick());
        }
        let tick = self.tick();
        let source = zestloops_model::ClipSource::Pattern(self.pattern);
        let clip = self.project().clips.iter().find(|c| {
            c.source == source && !c.mute && c.start as f64 <= tick && tick < c.end() as f64
        })?;
        Some((tick - clip.start as f64 + clip.offset as f64) % self.current_pattern().length().max(1) as f64)
    }

    fn chord_shown(&self, notes: &[Note], playhead: Option<f64>) -> Option<String> {
        let picked: Vec<u8> = notes.iter().filter(|n| self.notes.selected.contains(&(n.start, n.key))).map(|n| n.key).collect();
        if picked.len() > 1 {
            return chord_name(&picked);
        }
        let at = playhead?;
        let heard = notes.iter().filter(|n| !n.mute && !n.slide && n.start as f64 <= at && at < n.end() as f64);
        chord_name(&heard.map(|n| n.key).collect::<Vec<_>>())
    }

    pub fn roll(&self, channel: &zestloops_model::Channel) -> Roll {
        let v = &self.notes;
        let pattern = self.current_pattern();
        let notes = pattern.notes_of(channel.id).iter().map(|n| (*n, v.selected.contains(&(n.start, n.key)))).collect();
        let project = self.project();
        let ghosts = if v.ghosts {
            let others = project.channels.iter().filter(|other| other.id != channel.id);
            others.flat_map(|o| pattern.notes_of(o.id).iter().map(|n| (*n, rgb(o.color), o.id))).collect()
        } else {
            Vec::new()
        };
        let playhead = self.pattern_tick();
        Roll {
            named: self.chord_shown(pattern.notes_of(channel.id), playhead),
            edges: v.snap == Snap::Edges,
            notes,
            held: self.held_notes(channel.id),
            ghosts,
            from: v.from,
            scale: v.scale,
            top: v.top,
            key_height: v.key_height,
            grid: v.snap.ticks(project.meter),
            tool: v.tool,
            chord: v.chord,
            length: v.length,
            end: pattern.length(),
            meter: project.meter,
            playhead,
            color: rgb(channel.color),
            sounding: v.sounding.filter(|s| s.0 == channel.id).map(|s| s.1),
            pressed: self.pressed_keys.0,
            root: v.root,
            note_scale: v.note_scale,
            property: v.property,
            names: self.pad_names(&channel.device),
            slide: v.slide,
            revision: fingerprint((self.history.revision(), self.history.generation(), channel.id, pattern.id)),
        }
    }

    pub fn effects_beside_notes(&self) -> bool {
        self.notes.effects.unwrap_or(self.main_width() >= 900.0 || self.page_height(Dock::Notes) >= 480.0)
    }

    pub fn notes_view(&self) -> Element<'_, Message> {
        let c = colors();
        let v = &self.notes;
        let Some(channel) = self.current_channel() else {
            return container(label("Add a channel to write notes for it.", 14.0, c.muted)).center(Length::Fill).into();
        };
        let project = self.project();
        let roll = self.roll(channel);
        let act = |act: NotesAct| Some(Message::Notes(act));
        let tool = |name: &str, hint: &str, tool: Tool| {
            icon_button(name, hint, if v.tool == tool { Look::On } else { Look::Plain }, act(NotesAct::Tool(tool)))
        };
        let along = ScrollBar {
            from: v.from,
            per_pixel: 1.0 / v.scale as f64,
            whole: self.current_pattern().length() as f64,
            room: 0.25,
            inset: KEYS_WIDTH,
            to: |from| Message::Notes(NotesAct::ScrollTo(from)),
        };
        let channels: Vec<ChannelName> = project.channels.iter().map(|c| ChannelName(c.id, c.name.clone())).collect();
        let current = channels.iter().find(|n| n.0 == channel.id).cloned();
        let tools = row![
            choose(channels, current, 170, |n| Message::OpenNotes(n.0)),
            space::horizontal().width(4),
            tool("pencil", "Draw notes", Tool::Draw),
            tool("select", "Select notes", Tool::Select),
            tool("hand", "Drag the view. The middle mouse button does this with every tool", Tool::Hand),
            tool("cut", "Cut notes", Tool::Cut),
            space::horizontal().width(4),
            named("Snap", choose(Snap::ALL.to_vec(), Some(v.snap), 104, |s| Message::Notes(NotesAct::Snap(s)))),
            named("Chord", choose(Chord::ALL.to_vec(), Some(v.chord), 104, |s| Message::Notes(NotesAct::Chord(s)))),
            letter("G", "Show the notes of the other channels", v.ghosts, c.audio, Message::Notes(NotesAct::Ghosts)),
            letter("S", "Slide notes: a held note moves to their key", v.slide, c.warm, Message::Notes(NotesAct::Slide)),
            icon_button(
                "knob",
                "Show the effects of this channel and of the pattern",
                if self.effects_beside_notes() { Look::On } else { Look::Plain },
                act(NotesAct::Effects),
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let actions = row![
            menu_button(label(v.property.name(), SMALL, c.text).into(), "What the bars below the notes show", |at| {
                Message::OpenPopup(Popup::NoteProperty(false), at)
            }),
            named("Scale", choose(ROOTS.to_vec(), Some(ROOTS[v.root as usize]), 58, |r| {
                Message::Notes(NotesAct::Root(ROOTS.iter().position(|n| *n == r).unwrap_or(0) as u8))
            })),
            choose(Scale::ALL.to_vec(), Some(v.note_scale), 140, |s| Message::Notes(NotesAct::Scale(s))),
            small("Quantise", NotesAct::Quantise),
            small("Duplicate", NotesAct::Duplicate),
            menu_button(label("Tools", SMALL, c.text).into(), "Change the selected notes, or all of them", |at| Message::OpenPopup(Popup::NoteTools, at)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let bar: Element<Message> = if self.main_width() < 1220.0 {
            column![tools.wrap().vertical_spacing(6), actions.wrap().vertical_spacing(6)].spacing(6).into()
        } else {
            row![tools, space::horizontal(), actions].spacing(6).align_y(Alignment::Center).into()
        };
        let mut top = column![bar].spacing(6);
        if self.effects_beside_notes() {
            top = top.push(self.effects_strip());
        }
        column![
            container(top).padding([6, 10]).width(Length::Fill),
            canvas::Canvas::new(roll).width(Length::Fill).height(Length::Fill),
            along.view(),
        ]
        .into()
    }
}

fn small(name: &'static str, act: NotesAct) -> Element<'static, Message> {
    iced::widget::button(label(name, SMALL, colors().text))
        .padding([5, 8])
        .style(theme::button_style(Look::Raised))
        .on_press(Message::Notes(act))
        .into()
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChannelName(pub ChannelId, pub String);

impl std::fmt::Display for ChannelName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}
