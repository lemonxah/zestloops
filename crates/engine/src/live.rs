use std::collections::{HashMap, VecDeque};

use zeststepper_model::{ChannelId, Note, TICKS_PER_QUARTER, Tick};

pub use crate::engine::LiveNote as Taken;
use crate::engine::LiveNote;

#[derive(Debug, Default)]
pub struct Take {
    open: HashMap<(ChannelId, u8), (f64, f32)>,
}

pub fn snap(tick: f64, grid: Tick) -> Tick {
    let grid = grid.max(1) as f64;
    ((tick / grid).round() * grid).max(0.0) as Tick
}

impl Take {
    pub fn feed(&mut self, channel: ChannelId, live: LiveNote, length: Tick, grid: Tick) -> Option<Note> {
        if live.on {
            if live.recording {
                self.open.insert((channel, live.key), (live.tick, live.velocity));
            }
            return None;
        }
        let (start, velocity) = self.open.remove(&(channel, live.key))?;
        let held = if live.tick >= start { live.tick - start } else { live.tick + length as f64 - start };
        let start = snap(start, grid) % length.max(1);
        let mut note = Note::new(start, snap(held, grid).max(grid.max(30)), live.key);
        note.velocity = velocity;
        Some(note)
    }

    pub fn clear(&mut self) {
        self.open.clear();
    }
}

const REMEMBERED: usize = 8192;
const SILENCE: f64 = 4.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Phrase {
    pub place: Option<f64>,
    pub notes: Vec<(ChannelId, Note)>,
}

#[derive(Debug, Default)]
pub struct Memory {
    played: VecDeque<(ChannelId, LiveNote)>,
}

impl Memory {
    pub fn keep(&mut self, channel: ChannelId, live: LiveNote) {
        if self.played.len() >= REMEMBERED {
            self.played.pop_front();
        }
        self.played.push_back((channel, live));
    }

    pub fn is_empty(&self) -> bool {
        self.played.is_empty()
    }

    pub fn last_phrase(&self, bpm: f64) -> Option<Phrase> {
        let mut found: Vec<(ChannelId, LiveNote, f64)> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        let mut silent_since = f64::NEG_INFINITY;
        for &(channel, live) in &self.played {
            if live.on {
                if open.is_empty() && live.seconds - silent_since > SILENCE {
                    found.clear();
                }
                open.push(found.len());
                found.push((channel, live, live.seconds));
            } else if let Some(at) = open.iter().position(|i| (found[*i].0, found[*i].1.key) == (channel, live.key)) {
                found[open.swap_remove(at)].2 = live.seconds;
                silent_since = live.seconds;
            }
        }
        let last = self.played.back()?.1.seconds;
        open.into_iter().for_each(|i| found[i].2 = last);
        let first = found.first()?.1;
        let ticks = |seconds: f64| ((seconds - first.seconds) * bpm / 60.0 * TICKS_PER_QUARTER as f64).round() as Tick;
        let notes = found.iter().map(|(channel, live, end)| {
            let start = ticks(live.seconds);
            (*channel, Note { velocity: live.velocity, ..Note::new(start, (ticks(*end) - start).max(30), live.key) })
        });
        Some(Phrase { place: first.running.then_some(first.tick), notes: notes.collect() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_take_becomes_notes_on_the_grid() {
        let mut take = Take::default();
        let id = ChannelId(1);
        let live = |on, tick| LiveNote { channel: 0, key: 64, velocity: 0.5, on, tick, seconds: 0.0, running: true, recording: true };
        assert_eq!(take.feed(id, live(true, 250.0), 3840, 240), None);
        let note = take.feed(id, live(false, 700.0), 3840, 240).unwrap();
        assert_eq!((note.start, note.length, note.key, note.velocity), (240, 480, 64, 0.5));
        take.feed(id, live(true, 3800.0), 3840, 240);
        let note = take.feed(id, live(false, 200.0), 3840, 240).unwrap();
        assert_eq!((note.start, note.length), (0, 240));
        assert_eq!(take.feed(id, live(false, 900.0), 3840, 240), None);
    }

    #[test]
    fn the_last_phrase_is_remembered() {
        let mut memory = Memory::default();
        let mut play = |key, on, seconds| {
            let live = LiveNote { channel: 0, key, velocity: 0.5, on, tick: 960.0, seconds, running: false, recording: false };
            memory.keep(ChannelId(1), live);
        };
        [(50, true, 1.0), (50, false, 1.5), (60, true, 9.0), (64, true, 9.5), (60, false, 10.0)].into_iter().for_each(|(k, on, s)| play(k, on, s));
        [(64, false, 10.0), (67, true, 11.0), (67, false, 11.25), (12, false, 11.3)].into_iter().for_each(|(k, on, s)| play(k, on, s));
        let phrase = memory.last_phrase(120.0).unwrap();
        let notes: Vec<_> = phrase.notes.iter().map(|(_, n)| (n.start, n.length, n.key)).collect();
        assert_eq!(notes, [(0, 1920, 60), (960, 960, 64), (3840, 480, 67)]);
        assert_eq!((phrase.place, Memory::default().last_phrase(120.0)), (None, None));
    }
}
