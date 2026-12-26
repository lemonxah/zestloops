use crate::common::{DelayLine, OnePole, Smooth, wrap};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

const ROOTS: &[&str] = &["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const SCALES: &[&str] = &["All notes", "Major", "Minor", "Harmonic minor", "Major pentatonic", "Minor pentatonic", "Blues"];
const STEPS: [&[u8]; 7] = [
    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    &[0, 2, 4, 5, 7, 9, 11],
    &[0, 2, 3, 5, 7, 8, 10],
    &[0, 2, 3, 5, 7, 8, 11],
    &[0, 2, 4, 7, 9],
    &[0, 3, 5, 7, 10],
    &[0, 3, 5, 6, 7, 10],
];

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("root", "Key", ROOTS, 0),
    ParamSpec::choice("scale", "Scale", SCALES, 0),
    ParamSpec::millis("speed", "Speed", 500.0, 30.0),
    ParamSpec::percent("amount", "Amount", 100.0),
    ParamSpec::linear("shift", "Shift", (-12.0, 12.0), 0.0, "st"),
    ParamSpec::linear("sure", "Strictness", (0.0, 100.0), 50.0, "%"),
];

const ROOT: usize = index(PARAMS, "root");
const SCALE: usize = index(PARAMS, "scale");
const SPEED: usize = index(PARAMS, "speed");
const AMOUNT: usize = index(PARAMS, "amount");
const SHIFT: usize = index(PARAMS, "shift");
const SURE: usize = index(PARAMS, "sure");
const THIN: usize = 2;
const WINDOW: usize = 1024;
const LONGEST: usize = 400;
const EVERY: usize = 512;

pub struct Detector {
    rate: f32,
    data: Vec<f32>,
    difference: Vec<f32>,
}

impl Detector {
    pub fn new(rate: f32) -> Self {
        Self { rate, data: vec![0.0; WINDOW + LONGEST], difference: vec![0.0; LONGEST] }
    }

    pub fn load(&mut self, sample: impl Fn(usize) -> f32) {
        self.data.iter_mut().enumerate().for_each(|(i, x)| *x = sample(i));
    }

    pub fn hertz(&mut self, loose: f32) -> Option<f32> {
        let energy: f32 = self.data[..WINDOW].iter().map(|x| x * x).sum();
        if energy < 1e-4 * WINDOW as f32 * 0.01 {
            return None;
        }
        let mut sum = 0.0;
        self.difference[0] = 1.0;
        for lag in 1..LONGEST {
            let pairs = self.data[..WINDOW].iter().zip(&self.data[lag..lag + WINDOW]);
            let total: f32 = pairs.map(|(a, b)| (a - b) * (a - b)).sum();
            sum += total;
            self.difference[lag] = if sum > 0.0 { total * lag as f32 / sum } else { 1.0 };
        }
        let shortest = (self.rate / 1200.0) as usize;
        let mut lag = (shortest.max(2)..LONGEST - 1).find(|l| self.difference[*l] < loose)?;
        while lag + 1 < LONGEST - 1 && self.difference[lag + 1] < self.difference[lag] {
            lag += 1;
        }
        let (a, b, c) = (self.difference[lag - 1], self.difference[lag], self.difference[lag + 1]);
        let bend = a - 2.0 * b + c;
        let fine = if bend.abs() > 1e-9 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 };
        Some(self.rate / (lag as f32 + fine))
    }
}

pub fn nearest_in_scale(key: f32, root: usize, scale: usize) -> f32 {
    let steps = STEPS[scale.min(STEPS.len() - 1)];
    let octave = ((key - root as f32) / 12.0).floor();
    let all = (-1..=1).flat_map(|turn| steps.iter().map(move |s| (octave + turn as f32) * 12.0 + root as f32 + *s as f32));
    all.min_by(|a, b| (a - key).abs().total_cmp(&(b - key).abs())).unwrap_or(key)
}

pub struct Tuner {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    lines: [DelayLine; 2],
    listen: DelayLine,
    soft: OnePole,
    detector: Detector,
    count: usize,
    period: f32,
    bend: Smooth,
    lag: f32,
    old: f32,
    fade: f32,
}

pub fn latency(rate: f32) -> usize {
    (0.005 * rate) as usize
}

impl Tuner {
    pub fn new(rate: f32) -> Self {
        let line = DelayLine::new((rate * 0.1) as usize);
        let mut soft = OnePole::default();
        soft.set(2500.0, rate);
        let lag = 0.005 * rate;
        Self {
            rate,
            params: Values::new(PARAMS),
            lines: [line.clone(), line],
            listen: DelayLine::new((WINDOW + LONGEST + 1) * THIN),
            soft,
            detector: Detector::new(rate / THIN as f32),
            count: 0,
            period: rate / 200.0,
            bend: Smooth::new(0.0, rate),
            lag,
            old: lag,
            fade: 1.0,
        }
    }
}

impl Effect for Tuner {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(DelayLine::reset);
        self.listen.reset();
        self.soft.reset();
        self.bend.set(0.0);
        self.bend.snap();
        (self.lag, self.old, self.fade) = (0.005 * self.rate, 0.005 * self.rate, 1.0);
    }

    fn latency(&self) -> usize {
        latency(self.rate)
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let p = &self.params;
        let low = 0.0015 * self.rate;
        let mut bend = self.bend.with_time(p.seconds(SPEED).max(0.001) * 0.5, self.rate);
        let mut ratio = 2f32.powf((bend.next() + p.get(SHIFT)) / 12.0);
        for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
            self.lines[0].push(*l);
            self.lines[1].push(*r);
            self.listen.push(self.soft.low((*l + *r) * 0.5));
            self.count += 1;
            if self.count >= EVERY {
                self.count = 0;
                let listen = &self.listen;
                self.detector.load(|i| listen.read(i * THIN));
                let found = self.detector.hertz(0.4 - p.part(SURE) * 0.35);
                bend.set(0.0);
                if let Some(hertz) = found {
                    self.period = self.rate / hertz;
                    let key = 69.0 + 12.0 * (hertz / 440.0).log2();
                    bend.set((nearest_in_scale(key, p.whole(ROOT), p.whole(SCALE)) - key) * p.part(AMOUNT));
                }
            }
            let shift = bend.next();
            if i % 8 == 0 {
                ratio = 2f32.powf((shift + p.get(SHIFT)) / 12.0);
            }
            self.lag += 1.0 - ratio;
            self.old += 1.0 - ratio;
            if self.fade >= 1.0 {
                let turns = (low / self.period).ceil().max(1.0) * self.period;
                let high = low + turns.max(low) * 2.0;
                if self.lag < low {
                    (self.old, self.lag, self.fade) = (self.lag, self.lag + turns, 0.0);
                } else if self.lag > high {
                    (self.old, self.lag, self.fade) = (self.lag, self.lag - turns, 0.0);
                }
            }
            self.fade = (self.fade + 1.0 / low).min(1.0);
            let part = wrap(self.fade * 0.5) * 2.0;
            let part = if self.fade >= 1.0 { 1.0 } else { part * part * (3.0 - 2.0 * part) };
            let read = |line: &DelayLine| {
                let new = line.read_between(self.lag.max(0.0));
                if part >= 1.0 { new } else { new * part + line.read_between(self.old.max(0.0)) * (1.0 - part) }
            };
            (*l, *r) = (read(&self.lines[0]), read(&self.lines[1]));
        }
        self.bend = bend;
    }
}
