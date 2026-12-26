use std::collections::VecDeque;

use zeststepper_model::{ChannelId, Note, PatternId, TICKS_PER_QUARTER, Tick};

pub use crate::engine::LiveNote as Taken;
use crate::engine::LiveNote;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Open {
    pub pattern: PatternId,
    pub channel: ChannelId,
    pub key: u8,
    pub velocity: f32,
    pub start: f64,
    pub tick: f64,
    pub seconds: f64,
}

impl Open {
    pub fn held(&self, tick: f64, seconds: f64, turn: Option<f64>, bpm: f64) -> f64 {
        let held = tick - self.tick;
        let Some(turn) = turn.filter(|t| *t > 0.0) else { return held.max(0.0) };
        let real = (seconds - self.seconds) * bpm / 60.0 * TICKS_PER_QUARTER as f64;
        let turns = ((real - held) / turn).round().max(if held < 0.0 { 1.0 } else { 0.0 });
        (held + turns * turn).clamp(0.0, turn)
    }
}

#[derive(Debug, Default)]
pub struct Take {
    open: Vec<Open>,
}

pub fn snap(tick: f64, grid: Tick) -> Tick {
    let grid = grid.max(1) as f64;
    ((tick / grid).round() * grid).max(0.0) as Tick
}

impl Take {
    pub fn press(&mut self, pattern: PatternId, channel: ChannelId, live: LiveNote, start: f64) {
        self.release(channel, live.key);
        let LiveNote { key, velocity, tick, seconds, .. } = live;
        self.open.push(Open { pattern, channel, key, velocity, start, tick, seconds });
    }

    pub fn release(&mut self, channel: ChannelId, key: u8) -> Option<Open> {
        let at = self.open.iter().position(|o| (o.channel, o.key) == (channel, key))?;
        Some(self.open.remove(at))
    }

    pub fn open(&self) -> &[Open] {
        &self.open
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
    fn a_held_key_is_measured_across_the_turn_of_the_loop() {
        let mut take = Take::default();
        let (pattern, channel) = (PatternId(1), ChannelId(1));
        let mut held = |from: f64, to: f64, seconds: f64, turn: Option<f64>| {
            let live = LiveNote { channel: 0, key: 64, velocity: 0.5, on: true, tick: from, seconds: 1.0, running: true, recording: true };
            take.press(pattern, channel, live, from);
            let open = take.release(channel, 64).unwrap();
            assert_eq!((open.start, open.velocity, take.release(channel, 64)), (from, 0.5, None));
            open.held(to, 1.0 + seconds, turn, 120.0)
        };
        assert_eq!(held(250.0, 700.0, 450.0 / 1920.0, Some(3840.0)), 450.0);
        assert_eq!(held(3800.0, 200.0, 240.0 / 1920.0, Some(3840.0)), 240.0);
        assert_eq!(held(100.0, 200.0, 2.052, Some(3840.0)), 3840.0);
        assert_eq!(held(100.0, 9000.0, 5.0, None), 8900.0);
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
