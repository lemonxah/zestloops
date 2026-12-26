use std::sync::Arc;

use crate::common::{Envelope, Glide, SPARE, free_voice, nearest_glide, pan_gains};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Instrument, NoteOn, Sample};

pub const FIRST_KEY: u8 = 60;
const PARTS: [usize; 6] = [0, 4, 8, 16, 32, 64];

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("cut", "Cut", &["At the hits", "4 parts", "8 parts", "16 parts", "32 parts", "64 parts"], 0),
    ParamSpec::percent("sense", "Sensitivity", 50.0),
    ParamSpec::integer("tune", "Tune", (-24.0, 24.0), 0.0, "st"),
    ParamSpec::toggle("hold", "Play to end", true),
    ParamSpec::toggle("alone", "One at a time", true),
    ParamSpec::toggle("reverse", "Reverse", false),
    ParamSpec::millis("attack", "Attack", 1000.0, 0.0),
    ParamSpec::millis("release", "Release", 5000.0, 20.0),
];

const CUT: usize = index(PARAMS, "cut");
const SENSE: usize = index(PARAMS, "sense");
const TUNE: usize = index(PARAMS, "tune");
const HOLD: usize = index(PARAMS, "hold");
const ALONE: usize = index(PARAMS, "alone");
const REVERSE: usize = index(PARAMS, "reverse");
const ATTACK: usize = index(PARAMS, "attack");
const RELEASE: usize = index(PARAMS, "release");
const VOICES: usize = 16 + SPARE;
const MOST: usize = 128 - FIRST_KEY as usize;
const FADE: f64 = 64.0;
const PART: usize = 16;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hits(Vec<(usize, f32)>);

impl Hits {
    pub fn of(sample: &Sample) -> Self {
        let step = ((sample.rate * 0.005) as usize).max(1);
        let level = |i: usize| {
            let from = i * step;
            let to = (from + step).min(sample.len());
            let side = |data: &[f32]| data[from..to].windows(2).map(|w| (w[1] - w[0]).abs() + w[1].abs() * 0.1).sum::<f32>();
            (side(&sample.left) + sample.right.as_deref().map_or(0.0, side)) / step as f32
        };
        let levels: Vec<f32> = (0..sample.len().div_ceil(step)).map(level).collect();
        let loudest = levels.iter().fold(1e-6f32, |a, x| a.max(*x));
        let rise = |i: usize| {
            let before = &levels[i.saturating_sub(6)..i];
            let mean = before.iter().sum::<f32>() / before.len().max(1) as f32;
            (levels[i] - mean).max(0.0) / loudest
        };
        let rises: Vec<f32> = (0..levels.len()).map(rise).collect();
        let near = 10;
        let highest = |i: usize| {
            let around = &rises[i.saturating_sub(near)..(i + near).min(rises.len())];
            rises[i] > 0.01 && around.iter().all(|x| *x <= rises[i])
        };
        let start = |i: usize| {
            let (from, to) = (i.saturating_sub(3) * step, ((i + 1) * step).min(sample.len()));
            let peak = |from: usize, to: usize| sample.left[from..to].iter().fold(0.0f32, |a, x| a.max(x.abs()));
            let quiet = peak(from.saturating_sub(step * 2), from);
            let least = (peak(from, to) * 0.05).max(quiet * 1.2);
            from + sample.left[from..to].iter().position(|x| x.abs() >= least).unwrap_or(0)
        };
        let mut found: Vec<(usize, f32)> = (1..rises.len()).filter(|i| highest(*i)).map(|i| (start(i), rises[i])).collect();
        found.dedup_by_key(|f| f.0);
        found.retain(|f| f.0 > near * step);
        Self(found)
    }

    fn at(&self, parts: usize, sense: f32, length: usize, number: usize) -> Option<usize> {
        if parts > 0 {
            return (number < parts).then(|| number * length / parts);
        }
        if number == 0 {
            return Some(0);
        }
        let least = (1.0 - sense).powi(3).max(0.01);
        self.0.iter().filter(|h| h.1 >= least).nth(number - 1).map(|h| h.0)
    }

    pub fn cuts(&self, cut: f32, sense: f32, length: usize) -> Vec<usize> {
        let parts = PARTS[(cut as usize).min(PARTS.len() - 1)];
        (0..MOST).map_while(|n| self.at(parts, sense * 0.01, length, n)).collect()
    }
}

#[derive(Clone, Copy, Default)]
struct Voice {
    id: u32,
    position: f64,
    range: (f64, f64),
    key: Glide,
    first: f32,
    gains: (f32, f32),
    envelope: Envelope,
    age: u64,
}

pub struct Slicer {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    sample: Option<Arc<Sample>>,
    hits: Hits,
    voices: [Voice; VOICES],
    age: u64,
}

impl Slicer {
    pub fn new(rate: f32, sample: Option<Arc<Sample>>) -> Self {
        let hits = sample.as_deref().map(Hits::of).unwrap_or_default();
        Self { rate, params: Values::new(PARAMS), sample, hits, voices: [Voice::default(); VOICES], age: 0 }
    }
}

impl Instrument for Slicer {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn note_on(&mut self, note: NoteOn) {
        let Some(length) = self.sample.as_ref().map(|s| s.len()).filter(|n| *n > 0) else { return };
        let number = note.key.round() as i32 - FIRST_KEY as i32;
        let Ok(number) = usize::try_from(number) else { return };
        let (parts, sense) = (PARTS[self.params.whole(CUT)], self.params.part(SENSE));
        let Some(start) = self.hits.at(parts, sense, length, number) else { return };
        let end = self.hits.at(parts, sense, length, number + 1).unwrap_or(length);
        if self.params.on(ALONE) {
            self.voices.iter_mut().for_each(|v| v.envelope.cut());
        }
        let mut envelope = Envelope::default();
        envelope.feel(note.feel);
        envelope.set(self.params.seconds(ATTACK), 0.0, 1.0, self.params.seconds(RELEASE), self.rate);
        envelope.start();
        let (left, right) = pan_gains(note.pan);
        self.age += 1;
        let range = (start as f64, end as f64);
        let voice = Voice {
            id: note.id,
            position: if self.params.on(REVERSE) { range.1 - 1.0 } else { range.0 },
            range,
            key: Glide::at(note.key),
            first: note.key.round(),
            gains: (left * note.velocity, right * note.velocity),
            envelope,
            age: self.age,
        };
        if let Some(slot) = free_voice(&mut self.voices, |v| v.envelope.use_since(v.age), |v| v.envelope.cut()) {
            *slot = voice;
        }
    }

    fn note_off(&mut self, id: u32) {
        if !self.params.on(HOLD) {
            self.voices.iter_mut().filter(|v| v.id == id).for_each(|v| v.envelope.release());
        }
    }

    fn slide(&mut self, key: f32, frames: f32) {
        let held = self.voices.iter_mut().filter(|v| v.envelope.is_held()).map(|v| &mut v.key);
        if let Some(glide) = nearest_glide(held, key) {
            glide.toward(key, frames);
        }
    }

    fn reset(&mut self) {
        self.voices.iter_mut().for_each(|v| v.envelope.cut());
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], _: &Context) {
        let Some(sample) = &self.sample else { return };
        let speed = (sample.rate / self.rate) as f64 * 2f64.powf(self.params.get(TUNE) as f64 / 12.0);
        let reverse = self.params.on(REVERSE);
        for voice in self.voices.iter_mut().filter(|v| v.envelope.is_on()) {
            let (start, end) = voice.range;
            let mut speed = speed;
            let own = speed;
            for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
                if i % PART == 0 {
                    speed = own * 2f64.powf((voice.key.advance(PART as f32) - voice.first) as f64 / 12.0);
                }
                if voice.position >= end || voice.position < start {
                    voice.envelope.stop();
                    break;
                }
                let rest = if reverse { voice.position - start } else { end - voice.position };
                let level = voice.envelope.next() * (rest / (FADE * speed)).min(1.0) as f32;
                let (a, b) = sample.heard(voice.position, speed, None);
                *l += a * level * voice.gains.0;
                *r += b * level * voice.gains.1;
                voice.position += if reverse { -speed } else { speed };
                if !voice.envelope.is_on() {
                    break;
                }
            }
        }
    }
}
