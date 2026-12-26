use serde::{Deserialize, Serialize};

use crate::time::{TICKS_PER_STEP, Tick};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Order {
    #[default]
    Off,
    Up,
    Down,
    UpDown,
    Played,
    Random,
    Chord,
}

impl Order {
    pub const ALL: [Self; 7] = [Self::Off, Self::Up, Self::Down, Self::UpDown, Self::Played, Self::Random, Self::Chord];

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Up => "Up",
            Self::Down => "Down",
            Self::UpDown => "Up and down",
            Self::Played => "As played",
            Self::Random => "Random",
            Self::Chord => "Whole chord",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Arp {
    pub order: Order,
    pub step: Tick,
    pub octaves: u8,
    pub gate: f32,
}

impl Default for Arp {
    fn default() -> Self {
        Self { order: Order::Off, step: TICKS_PER_STEP, octaves: 1, gate: 0.8 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Echo {
    pub count: u8,
    pub time: Tick,
    pub level: f32,
    pub keys: i8,
}

impl Default for Echo {
    fn default() -> Self {
        Self { count: 0, time: TICKS_PER_STEP * 3, level: 0.6, keys: 0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    pub low: u8,
    pub high: u8,
    pub shift: i8,
}

impl Default for Zone {
    fn default() -> Self {
        Self { low: 0, high: 127, shift: 0 }
    }
}

impl Zone {
    pub fn takes(&self, key: f32) -> bool {
        (self.low as f32..=self.high as f32).contains(&key.round())
    }

    pub fn moved(&self, key: f32) -> f32 {
        key + self.shift as f32
    }

    pub fn is_whole(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    pub start: f64,
    pub end: f64,
    pub key: f32,
    pub velocity: f32,
    pub pan: f32,
    pub slide: bool,
    pub chance: f32,
    pub feel: [f32; 5],
}

pub fn pick(order: Order, turn: usize, count: usize) -> usize {
    match order {
        Order::Down => count - 1 - turn % count,
        Order::UpDown if count > 1 => {
            let at = turn % (count * 2 - 2);
            if at < count { at } else { count * 2 - 2 - at }
        }
        Order::Random => {
            let x = (turn as u32).wrapping_add(1).wrapping_mul(2_654_435_761);
            (x >> 12) as usize % count
        }
        _ => turn % count,
    }
}

impl Arp {
    pub fn ticks(&self) -> f64 {
        self.step.max(TICKS_PER_STEP / 8) as f64
    }

    pub fn gate(&self) -> f64 {
        self.gate.clamp(0.05, 1.0) as f64
    }

    pub fn octaves(&self) -> usize {
        self.octaves.clamp(1, 5) as usize
    }

    pub fn play(&self, notes: &[Heard]) -> Vec<Heard> {
        if self.order == Order::Off || notes.is_empty() {
            return notes.to_vec();
        }
        let (step, gate, octaves) = (self.ticks(), self.gate(), self.octaves());
        let mut sorted: Vec<Heard> = notes.iter().filter(|n| !n.slide).copied().collect();
        sorted.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.key.total_cmp(&b.key)));
        let mut out = Vec::new();
        let mut next = 0;
        while next < sorted.len() {
            let first = sorted[next].start;
            let mut end = sorted[next].end;
            let from = next;
            while next < sorted.len() && sorted[next].start < end - 1e-6 {
                end = end.max(sorted[next].end);
                next += 1;
            }
            let group = &sorted[from..next.max(from + 1)];
            next = next.max(from + 1);
            let mut turn = 0;
            let mut at = first;
            while at < end - 1e-6 {
                let mut held: Vec<Heard> = group.iter().filter(|n| n.start <= at + 1e-6 && n.end > at + 1e-6).copied().collect();
                if !held.is_empty() {
                    if self.order != Order::Played {
                        held.sort_by(|a, b| a.key.total_cmp(&b.key));
                    }
                    let count = held.len() * octaves;
                    let mut push = |i: usize, octave: usize| {
                        let key = held[i].key + octave as f32 * 12.0;
                        out.push(Heard { start: at, end: at + step * gate, key, ..held[i] });
                    };
                    if self.order == Order::Chord {
                        (0..held.len()).for_each(|i| push(i, turn % octaves));
                    } else {
                        let i = pick(self.order, turn, count);
                        push(i % held.len(), i / held.len());
                    }
                    turn += 1;
                }
                at += step;
            }
        }
        out
    }
}

impl Echo {
    pub fn turns(&self) -> impl Iterator<Item = (u8, f32)> + use<> {
        let level = self.level.clamp(0.0, 1.0);
        (1..=self.count.min(32)).map(move |turn| (turn, level.powi(turn as i32))).take_while(|(_, level)| *level >= 0.02)
    }

    pub fn play(&self, notes: &mut Vec<Heard>) {
        let time = self.time.max(1) as f64;
        let own = notes.len();
        for (turn, level) in self.turns() {
            for i in 0..own {
                let note = notes[i];
                let late = time * turn as f64;
                let key = note.key + self.keys as f32 * turn as f32;
                if (0.0..=127.0).contains(&key) && !note.slide {
                    notes.push(Heard { start: note.start + late, end: note.end + late, key, velocity: note.velocity * level, ..note });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(start: f64, end: f64, key: f32) -> Heard {
        Heard { start, end, key, velocity: 0.8, pan: 0.0, slide: false, chance: 1.0, feel: [0.0; 5] }
    }

    #[test]
    fn a_chord_becomes_steps() {
        let chord = [note(0.0, 1920.0, 60.0), note(0.0, 1920.0, 64.0), note(0.0, 960.0, 67.0)];
        let keys = |order, octaves| -> Vec<f32> {
            Arp { order, octaves, ..Arp::default() }.play(&chord).iter().map(|n| n.key).collect()
        };
        assert_eq!(keys(Order::Up, 1), [60.0, 64.0, 67.0, 60.0, 60.0, 64.0, 60.0, 64.0]);
        assert_eq!(keys(Order::Down, 1)[..3], [67.0, 64.0, 60.0]);
        assert_eq!(keys(Order::UpDown, 1)[..5], [60.0, 64.0, 67.0, 64.0, 60.0]);
        assert_eq!(keys(Order::Up, 2)[..4], [60.0, 64.0, 67.0, 72.0]);
        assert_eq!(keys(Order::Chord, 1).len(), 3 * 4 + 2 * 4);
        assert_eq!(keys(Order::Off, 1).len(), 3);
        let two = Arp { order: Order::Up, ..Arp::default() }.play(&[note(0.0, 240.0, 60.0), note(960.0, 1200.0, 62.0)]);
        assert_eq!(two.iter().map(|n| (n.start, n.key)).collect::<Vec<_>>(), [(0.0, 60.0), (960.0, 62.0)]);
        assert!((two[0].end - 192.0).abs() < 1e-3);
    }

    #[test]
    fn echoes_get_quieter_and_move() {
        let mut notes = vec![note(0.0, 240.0, 60.0)];
        Echo { count: 3, time: 480, level: 0.5, keys: 12 }.play(&mut notes);
        assert_eq!(notes.iter().map(|n| (n.start, n.key)).collect::<Vec<_>>(), [(0.0, 60.0), (480.0, 72.0), (960.0, 84.0), (1440.0, 96.0)]);
        assert!((notes[2].velocity - 0.2).abs() < 1e-6);
    }
}
