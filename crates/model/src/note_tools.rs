use std::collections::BTreeMap;

use crate::project::Note;
use crate::time::Tick;

pub const ROOTS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scale {
    #[default]
    Any,
    Major,
    Minor,
    HarmonicMinor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    MajorPentatonic,
    MinorPentatonic,
    Blues,
}

impl Scale {
    pub const ALL: [Self; 11] = [
        Self::Any,
        Self::Major,
        Self::Minor,
        Self::HarmonicMinor,
        Self::Dorian,
        Self::Phrygian,
        Self::Lydian,
        Self::Mixolydian,
        Self::MajorPentatonic,
        Self::MinorPentatonic,
        Self::Blues,
    ];

    fn steps(self) -> &'static [u8] {
        match self {
            Self::Any => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            Self::Major => &[0, 2, 4, 5, 7, 9, 11],
            Self::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Self::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            Self::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            Self::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            Self::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            Self::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            Self::MajorPentatonic => &[0, 2, 4, 7, 9],
            Self::MinorPentatonic => &[0, 3, 5, 7, 10],
            Self::Blues => &[0, 3, 5, 6, 7, 10],
        }
    }

    pub fn contains(self, root: u8, key: u8) -> bool {
        self.steps().contains(&((key as i32 - root as i32).rem_euclid(12) as u8))
    }

    pub fn nearest(self, root: u8, key: u8) -> u8 {
        let near = |by: i32| (0..128).contains(&(key as i32 + by)).then(|| (key as i32 + by) as u8);
        (0..12).flat_map(|d| [near(-d), near(d)]).flatten().find(|k| self.contains(root, *k)).unwrap_or(key)
    }
}

impl std::fmt::Display for Scale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Any => "All notes",
            Self::Major => "Major",
            Self::Minor => "Minor",
            Self::HarmonicMinor => "Harmonic minor",
            Self::Dorian => "Dorian",
            Self::Phrygian => "Phrygian",
            Self::Lydian => "Lydian",
            Self::Mixolydian => "Mixolydian",
            Self::MajorPentatonic => "Major pentatonic",
            Self::MinorPentatonic => "Minor pentatonic",
            Self::Blues => "Blues",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Property {
    #[default]
    Velocity,
    Pan,
    Fine,
    Chance,
    Release,
    Cutoff,
    Resonance,
    X,
    Y,
}

impl Property {
    pub fn next(self) -> Option<Self> {
        match self {
            Self::Velocity => Some(Self::Pan),
            Self::Pan => Some(Self::Fine),
            Self::Fine => Some(Self::Chance),
            Self::Chance => Some(Self::Release),
            Self::Release => Some(Self::Cutoff),
            Self::Cutoff => Some(Self::Resonance),
            Self::Resonance => Some(Self::X),
            Self::X => Some(Self::Y),
            Self::Y => None,
        }
    }

    pub fn all() -> impl Iterator<Item = Self> {
        std::iter::successors(Some(Self::Velocity), |p| p.next())
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Velocity => "Velocity",
            Self::Pan => "Pan",
            Self::Fine => "Fine pitch",
            Self::Chance => "Chance",
            Self::Release => "Release",
            Self::Cutoff => "Cutoff",
            Self::Resonance => "Resonance",
            Self::X => "Free control X",
            Self::Y => "Free control Y",
        }
    }

    pub fn centre(self) -> f32 {
        if matches!(self, Self::Velocity | Self::Chance) { 0.0 } else { 0.5 }
    }

    pub fn get(self, note: &Note) -> f32 {
        match self {
            Self::Velocity => note.velocity,
            Self::Pan => (note.pan + 1.0) / 2.0,
            Self::Fine => (note.fine / 100.0 + 1.0) / 2.0,
            Self::Chance => note.chance,
            Self::Release => (note.release + 1.0) / 2.0,
            Self::Cutoff => (note.cutoff + 1.0) / 2.0,
            Self::Resonance => (note.resonance + 1.0) / 2.0,
            Self::X => (note.x + 1.0) / 2.0,
            Self::Y => (note.y + 1.0) / 2.0,
        }
    }

    pub fn set(self, note: &mut Note, unit: f32) {
        let unit = unit.clamp(0.0, 1.0);
        let sided = if (unit - 0.5).abs() < 0.03 { 0.0 } else { unit * 2.0 - 1.0 };
        match self {
            Self::Velocity => note.velocity = unit.max(0.02),
            Self::Pan => note.pan = sided,
            Self::Fine => note.fine = (sided * 100.0).round(),
            Self::Chance => note.chance = if unit > 0.97 { 1.0 } else { unit },
            Self::Release => note.release = sided,
            Self::Cutoff => note.cutoff = sided,
            Self::Resonance => note.resonance = sided,
            Self::X => note.x = sided,
            Self::Y => note.y = sided,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteTool {
    Legato,
    Chop,
    Glue,
    Strum,
    ArpeggioUp,
    ArpeggioDown,
    ArpeggioUpDown,
    Reverse,
    Mirror,
    IntoScale,
    Slide,
    Mute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolContext {
    pub grid: Tick,
    pub end: Tick,
    pub root: u8,
    pub scale: Scale,
}

fn chords(notes: &[Note]) -> BTreeMap<Tick, Vec<Note>> {
    let mut chords: BTreeMap<Tick, Vec<Note>> = BTreeMap::new();
    for note in notes {
        chords.entry(note.start).or_default().push(*note);
    }
    chords.values_mut().for_each(|c| c.sort_by_key(|n| n.key));
    chords
}

fn legato(notes: &[Note], end: Tick) -> Vec<Note> {
    let starts: Vec<Tick> = chords(notes).into_keys().collect();
    let next = |start: Tick| starts.iter().copied().find(|s| *s > start).unwrap_or(end.max(start + 1));
    notes.iter().map(|n| Note { length: next(n.start) - n.start, ..*n }).collect()
}

fn chop(notes: &[Note], grid: Tick) -> Vec<Note> {
    let parts = |note: &Note| {
        let note = *note;
        (0..note.length.div_ceil(grid)).map(move |i| Note {
            start: note.start + i * grid,
            length: grid.min(note.length - i * grid),
            ..note
        })
    };
    notes.iter().flat_map(parts).collect()
}

fn glue(notes: &[Note]) -> Vec<Note> {
    let mut sorted = notes.to_vec();
    sorted.sort_by_key(|n| (n.key, n.start));
    let mut glued: Vec<Note> = Vec::new();
    for note in sorted {
        match glued.last_mut().filter(|last| last.key == note.key && last.end() >= note.start) {
            Some(last) => last.length = last.length.max(note.end() - last.start),
            None => glued.push(note),
        }
    }
    glued
}

fn strum(notes: &[Note], grid: Tick) -> Vec<Note> {
    let delay = (grid / 8).max(1);
    let spread = |chord: Vec<Note>| {
        chord.into_iter().enumerate().map(move |(i, note)| {
            let by = (delay * i as Tick).min(note.length.saturating_sub(1));
            Note { start: note.start + by, length: note.length - by, ..note }
        })
    };
    chords(notes).into_values().flat_map(spread).collect()
}

fn arpeggio(notes: &[Note], grid: Tick, order: impl Fn(usize, usize) -> usize) -> Vec<Note> {
    let play = |chord: Vec<Note>| {
        let length = chord.iter().map(|n| n.length).max().unwrap_or(0);
        let start = chord[0].start;
        let steps = length.div_ceil(grid) as usize;
        let count = chord.len();
        (0..steps).map(|step| {
            let at = step as Tick * grid;
            Note { start: start + at, length: grid.min(length - at), ..chord[order(step, count)] }
        }).collect::<Vec<_>>()
    };
    chords(notes).into_values().flat_map(play).collect()
}

fn up_and_down(step: usize, count: usize) -> usize {
    let turn = (count * 2).saturating_sub(2).max(1);
    let at = step % turn;
    if at < count { at } else { turn - at }
}

pub fn apply(tool: NoteTool, notes: &[Note], context: ToolContext) -> Vec<Note> {
    let grid = context.grid.max(30);
    let (Some(first), Some(last)) = (notes.iter().map(|n| n.start).min(), notes.iter().map(|n| n.end()).max()) else {
        return Vec::new();
    };
    let low = notes.iter().map(|n| n.key).min().unwrap_or(0);
    let high = notes.iter().map(|n| n.key).max().unwrap_or(0);
    match tool {
        NoteTool::Legato => legato(notes, context.end),
        NoteTool::Chop => chop(notes, grid),
        NoteTool::Glue => glue(notes),
        NoteTool::Strum => strum(notes, grid),
        NoteTool::ArpeggioUp => arpeggio(notes, grid, |step, count| step % count),
        NoteTool::ArpeggioDown => arpeggio(notes, grid, |step, count| count - 1 - step % count),
        NoteTool::ArpeggioUpDown => arpeggio(notes, grid, up_and_down),
        NoteTool::Reverse => notes.iter().map(|n| Note { start: first + (last - n.end()), ..*n }).collect(),
        NoteTool::Mirror => notes.iter().map(|n| Note { key: high - (n.key - low), ..*n }).collect(),
        NoteTool::Slide => {
            let slide = !notes.iter().all(|n| n.slide);
            notes.iter().map(|n| Note { slide, ..*n }).collect()
        }
        NoteTool::Mute => {
            let mute = !notes.iter().all(|n| n.mute);
            notes.iter().map(|n| Note { mute, ..*n }).collect()
        }
        NoteTool::IntoScale => {
            notes.iter().map(|n| Note { key: context.scale.nearest(context.root, n.key), ..*n }).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(start: Tick, length: Tick, key: u8) -> Note {
        Note::new(start, length, key)
    }

    fn run(tool: NoteTool, notes: &[Note]) -> Vec<(Tick, Tick, u8)> {
        let context = ToolContext { grid: 240, end: 3840, root: 0, scale: Scale::Major };
        apply(tool, notes, context).into_iter().map(|n| (n.start, n.length, n.key)).collect()
    }

    #[test]
    fn lengths_and_positions_change() {
        let tune = [note(0, 100, 60), note(480, 100, 64), note(480, 50, 67)];
        assert_eq!(run(NoteTool::Legato, &tune), [(0, 480, 60), (480, 3360, 64), (480, 3360, 67)]);
        assert_eq!(run(NoteTool::Chop, &[note(120, 500, 60)]), [(120, 240, 60), (360, 240, 60), (600, 20, 60)]);
        let split = [note(0, 240, 60), note(240, 240, 60), note(960, 240, 60), note(0, 240, 62)];
        assert_eq!(run(NoteTool::Glue, &split), [(0, 480, 60), (960, 240, 60), (0, 240, 62)]);
        assert_eq!(run(NoteTool::Reverse, &tune), [(480, 100, 60), (0, 100, 64), (50, 50, 67)]);
        assert!(run(NoteTool::Legato, &[]).is_empty());
    }

    #[test]
    fn chords_are_played_one_note_after_another() {
        let chord = [note(0, 960, 67), note(0, 960, 60), note(0, 960, 64)];
        let keys = |tool| run(tool, &chord).into_iter().map(|n| n.2).collect::<Vec<_>>();
        assert_eq!(keys(NoteTool::ArpeggioUp), [60, 64, 67, 60]);
        assert_eq!(keys(NoteTool::ArpeggioDown), [67, 64, 60, 67]);
        assert_eq!(keys(NoteTool::ArpeggioUpDown), [60, 64, 67, 64]);
        assert_eq!(run(NoteTool::Strum, &chord), [(0, 960, 60), (30, 930, 64), (60, 900, 67)]);
        assert_eq!(run(NoteTool::ArpeggioUpDown, &[note(0, 480, 60)]), [(0, 240, 60), (240, 240, 60)]);
    }

    #[test]
    fn properties_are_read_and_written() {
        let mut note = note(0, 1, 60);
        for (property, value) in [(Property::Velocity, 0.4), (Property::Pan, 0.25), (Property::Fine, 0.75), (Property::Chance, 0.5), (Property::Release, 0.8), (Property::Cutoff, 0.1), (Property::Resonance, 0.6)] {
            property.set(&mut note, value);
            assert!((property.get(&note) - value).abs() < 1e-6);
        }
        assert_eq!((note.velocity, note.pan, note.fine), (0.4, -0.5, 50.0));
        Property::Pan.set(&mut note, 0.51);
        Property::Velocity.set(&mut note, 0.0);
        assert_eq!((note.velocity, note.pan), (0.02, 0.0));
    }

    #[test]
    fn keys_follow_the_scale() {
        assert_eq!(run(NoteTool::IntoScale, &[note(0, 1, 61), note(0, 1, 64)]), [(0, 1, 60), (0, 1, 64)]);
        assert_eq!(run(NoteTool::Mirror, &[note(0, 1, 60), note(1, 1, 64), note(2, 1, 67)]), [(0, 1, 67), (1, 1, 63), (2, 1, 60)]);
        assert!(Scale::Minor.contains(9, 60) && !Scale::Minor.contains(9, 61));
        assert_eq!(Scale::Major.nearest(0, 127), 127);
    }
}
