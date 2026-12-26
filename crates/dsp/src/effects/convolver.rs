use std::sync::{Arc, Mutex};

use crate::common::{Biquad, Coefficients, DelayLine, Noise, chain, db_to_gain, decay_factor};
use crate::fft::Fft;
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect, Sample};

pub const SPACES: &[&str] = &["Room", "Hall", "Church", "Plate", "Spring", "Tunnel", "Sample"];
pub const OWN: usize = SPACES.len() - 1;
pub const BLOCK: usize = 512;
const SIZE: usize = BLOCK * 2;
const BINS: usize = BLOCK + 1;
const LONGEST: f32 = 8.0;
const FADE: usize = 128;

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("space", "Space", SPACES, 1),
    ParamSpec::percent("length", "Length", 100.0),
    ParamSpec::linear("before", "Pre-delay", (0.0, 250.0), 0.0, "ms"),
    ParamSpec::hertz("low_cut", "Low cut", (20.0, 2000.0), 100.0),
    ParamSpec::hertz("high_cut", "High cut", (500.0, 20_000.0), 12_000.0),
    ParamSpec::linear("width", "Width", (0.0, 150.0), 100.0, "%"),
    ParamSpec::linear("gain", "Wet level", (-24.0, 24.0), 0.0, "dB"),
    ParamSpec::percent("mix", "Mix", 25.0),
];

const SPACE: usize = index(PARAMS, "space");
const LENGTH: usize = index(PARAMS, "length");
const BEFORE: usize = index(PARAMS, "before");
const LOW_CUT: usize = index(PARAMS, "low_cut");
const HIGH_CUT: usize = index(PARAMS, "high_cut");
const WIDTH: usize = index(PARAMS, "width");
const GAIN: usize = index(PARAMS, "gain");
const MIX: usize = index(PARAMS, "mix");

struct Space {
    parts: usize,
    bins: [Vec<(f32, f32)>; 2],
}

impl Space {
    fn of(fft: &Fft, sides: [&[f32]; 2]) -> Self {
        let parts = sides[0].len().div_ceil(BLOCK).max(1);
        let energy: f32 = sides.iter().flat_map(|s| s.iter()).map(|x| x * x).sum::<f32>() * 0.5;
        let scale = 0.9 / energy.sqrt().max(1e-6);
        let bins = sides.map(|side| {
            let mut out = Vec::with_capacity(parts * BINS);
            for part in 0..parts {
                let (mut re, mut im) = (vec![0.0; SIZE], vec![0.0; SIZE]);
                let from = (part * BLOCK).min(side.len());
                let to = (from + BLOCK).min(side.len());
                re.iter_mut().zip(&side[from..to]).for_each(|(a, b)| *a = b * scale);
                fft.forward(&mut re, &mut im);
                out.extend(re[..BINS].iter().copied().zip(im[..BINS].iter().copied()));
            }
            out
        });
        Self { parts, bins }
    }

    fn sampled(fft: &Fft, sample: &Sample, rate: f32) -> Self {
        let step = sample.rate as f64 / rate as f64;
        let count = ((sample.len() as f64 / step) as usize).min((LONGEST * rate) as usize).max(1);
        let sides: (Vec<f32>, Vec<f32>) = (0..count).map(|i| sample.heard(i as f64 * step, step, None)).unzip();
        Self::of(fft, [&sides.0, &sides.1])
    }

    fn made(fft: &Fft, space: usize, rate: f32) -> Self {
        let (seconds, bright, dull, early) =
            [(0.5, 9000.0, 3500.0, 12), (2.4, 8000.0, 2200.0, 9), (5.5, 6000.0, 1200.0, 6), (1.8, 14_000.0, 6000.0, 0), (2.2, 5000.0, 2500.0, 0), (3.2, 3000.0, 900.0, 4)][space];
        let count = ((seconds * 1.25f32).min(LONGEST) * rate) as usize;
        let mut noise = Noise::default();
        (0..space * 1000).for_each(|_| _ = noise.next());
        let mut side = |other: usize| {
            let keep = decay_factor(seconds / 6.9, rate);
            let (mut level, mut low, mut out) = (1.0f32, [0.0f32; 2], vec![0.0; count]);
            for (i, x) in out.iter_mut().enumerate() {
                let along = i as f32 / count as f32;
                let hertz = bright * f32::powf(dull / bright, (along * 2.0).min(1.0));
                let mix = 1.0 - (-std::f32::consts::TAU * hertz / rate).exp();
                low[0] += (noise.next() - low[0]) * mix;
                low[1] += (low[0] - low[1]) * mix;
                let build = if early > 0 { (i as f32 / (rate * 0.03 * seconds.min(1.5))).min(1.0) } else { 1.0 };
                *x = low[1] * level * build / mix.sqrt();
                level *= keep;
            }
            for n in 0..early {
                let at = (0.004 + (n as f32 + 1.0) * 0.009 * seconds.min(2.0) * (1.0 + 0.23 * noise.next())) * rate;
                let sign = if (n + other).is_multiple_of(2) { 1.0 } else { -1.0 };
                if let Some(x) = out.get_mut(at as usize) {
                    *x += sign * 1.6 * 0.8f32.powi(n as i32);
                }
            }
            if space == 4 {
                let wave = out.clone();
                let bounce = (0.041 + other as f32 * 0.003) * rate;
                for (i, x) in out.iter_mut().enumerate() {
                    let t = (i as f32 % bounce) / rate;
                    let chirp = (std::f32::consts::TAU * (4200.0 * t - 38_000.0 * t * t)).sin();
                    *x = wave[i] * 0.25 + chirp * 0.25 * (-(i as f32) / (rate * 0.5)).exp() * (-t * 40.0).exp();
                }
            }
            if space == 5 {
                let back = (0.052 * rate) as usize + other * 113;
                (back..count).for_each(|i| out[i] += out[i - back] * 0.6);
            }
            out
        };
        let sides = [side(0), side(1)];
        Self::of(fft, [&sides[0], &sides[1]])
    }
}

type Made = Arc<Vec<Space>>;

fn spaces(fft: &Fft, rate: f32) -> Made {
    static MADE: Mutex<Vec<(u32, Made)>> = Mutex::new(Vec::new());
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, known)) = made.iter().find(|m| m.0 == rate as u32) {
        return known.clone();
    }
    let new: Made = Arc::new((0..OWN).map(|i| Space::made(fft, i, rate)).collect());
    made.push((rate as u32, new.clone()));
    new
}

struct Side {
    input: [f32; SIZE],
    output: [f32; BLOCK],
    past: Vec<(f32, f32)>,
    sum: Vec<(f32, f32)>,
    before: DelayLine,
    dry: DelayLine,
    filters: [Biquad; 2],
}

pub struct Convolver {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    fft: Fft,
    spaces: Made,
    own: Option<Space>,
    longest: usize,
    sides: [Side; 2],
    work: (Vec<f32>, Vec<f32>),
    newest: usize,
    at: usize,
    done: usize,
    used: (usize, f32),
    fades: (bool, bool),
}

fn add(sum: &mut [(f32, f32)], a: &[(f32, f32)], b: &[(f32, f32)], gain: f32) {
    for ((s, a), b) in sum.iter_mut().zip(a).zip(b) {
        s.0 += (a.0 * b.0 - a.1 * b.1) * gain;
        s.1 += (a.0 * b.1 + a.1 * b.0) * gain;
    }
}

impl Convolver {
    pub fn new(rate: f32, sample: Option<Arc<Sample>>) -> Self {
        let fft = Fft::new(SIZE);
        let spaces = spaces(&fft, rate);
        let own = sample.filter(|s| !s.is_empty()).map(|s| Space::sampled(&fft, &s, rate));
        let longest = spaces.iter().chain(&own).map(|s| s.parts).max().unwrap_or(1);
        let side = || Side {
            input: [0.0; SIZE],
            output: [0.0; BLOCK],
            past: vec![(0.0, 0.0); longest * BINS],
            sum: vec![(0.0, 0.0); BINS],
            before: DelayLine::new((rate * 0.26) as usize),
            dry: DelayLine::new(BLOCK + 1),
            filters: Default::default(),
        };
        let mut params = Values::new(PARAMS);
        if own.is_some() {
            params.set(SPACE, OWN as f32);
        }
        let sides = [side(), side()];
        let work = (vec![0.0; SIZE], vec![0.0; SIZE]);
        let used = (params.whole(SPACE), params.part(LENGTH));
        let fades = (false, false);
        let mut new = Self { rate, params, fft, spaces, own, longest, sides, work, newest: 0, at: 0, done: 1, used, fades };
        new.set_filters();
        new
    }

    fn set_filters(&mut self) {
        let low = Coefficients::high_pass(self.params.get(LOW_CUT), 0.707, self.rate);
        let high = Coefficients::low_pass(self.params.get(HIGH_CUT), 0.707, self.rate);
        for side in &mut self.sides {
            (side.filters[0].coefficients, side.filters[1].coefficients) = (low, high);
        }
    }

    fn wanted(&self) -> (usize, f32) {
        (self.params.whole(SPACE), self.params.part(LENGTH))
    }

    fn sum_up(&mut self, first: usize, wanted: usize, behind: usize) {
        let space = match (self.used.0, &self.own) {
            (OWN, Some(own)) => own,
            (OWN, None) => &self.spaces[0],
            (at, _) => &self.spaces[at],
        };
        let used = ((space.parts as f32 * self.used.1).ceil() as usize).max(1);
        for part in first..wanted.min(used) {
            let along = part as f32 / used as f32;
            let fade = if used < space.parts { 1.0 - along * along } else { 1.0 };
            let from = (self.newest + self.longest + behind - part) % self.longest * BINS;
            for (side, bins) in self.sides.iter_mut().zip(&space.bins) {
                add(&mut side.sum, &side.past[from..from + BINS], &bins[part * BINS..(part + 1) * BINS], fade);
            }
        }
    }

    fn turn(&mut self) {
        let next = (self.newest + 1) % self.longest;
        let (re, im) = (&mut self.work.0, &mut self.work.1);
        for (x, side) in re.iter_mut().zip(self.sides[0].input) {
            *x = side;
        }
        for (x, side) in im.iter_mut().zip(self.sides[1].input) {
            *x = side;
        }
        self.fft.forward(re, im);
        for bin in 0..BINS {
            let other = (SIZE - bin) % SIZE;
            let (a, b, c, d) = (re[bin], im[bin], re[other], im[other]);
            self.sides[0].past[next * BINS + bin] = ((a + c) * 0.5, (b - d) * 0.5);
            self.sides[1].past[next * BINS + bin] = ((b + d) * 0.5, (c - a) * 0.5);
        }
        self.newest = next;
        for side in &mut self.sides {
            side.input.copy_within(BLOCK.., 0);
            side.input[BLOCK..].fill(0.0);
        }
    }

    fn finish(&mut self) {
        let (re, im) = (&mut self.work.0, &mut self.work.1);
        let [a, b] = &mut self.sides;
        for bin in 0..BINS {
            let ((ar, ai), (br, bi)) = (a.sum[bin], b.sum[bin]);
            (re[bin], im[bin]) = (ar - bi, ai + br);
            if bin > 0 && bin < BLOCK {
                (re[SIZE - bin], im[SIZE - bin]) = (ar + bi, br - ai);
            }
        }
        self.fft.inverse(re, im);
        a.output.copy_from_slice(&re[BLOCK..]);
        b.output.copy_from_slice(&im[BLOCK..]);
        a.sum.fill((0.0, 0.0));
        b.sum.fill((0.0, 0.0));
    }
}

impl Effect for Convolver {
    fn set_param(&mut self, index: usize, value: f32) {
        if !self.params.set(index, value) {
            return;
        }
        match index {
            LOW_CUT | HIGH_CUT => self.set_filters(),
            SPACE | LENGTH if self.newest == 0 && self.at == 0 => self.used = self.wanted(),
            _ => {}
        }
    }

    fn reset(&mut self) {
        for side in &mut self.sides {
            side.input.fill(0.0);
            side.output.fill(0.0);
            side.past.fill((0.0, 0.0));
            side.sum.fill((0.0, 0.0));
            side.before.reset();
            side.dry.reset();
            side.filters.iter_mut().for_each(Biquad::reset);
        }
        (self.at, self.done, self.newest) = (0, 1, 0);
        (self.used, self.fades) = (self.wanted(), (false, false));
    }

    fn latency(&self) -> usize {
        BLOCK
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let mix = self.params.part(MIX);
        let (dry, wet) = ((2.0 * (1.0 - mix)).min(1.0), (2.0 * mix).min(1.0) * db_to_gain(self.params.get(GAIN)));
        let before = (self.params.seconds(BEFORE) * self.rate) as usize;
        let width = self.params.part(WIDTH);
        for (l, r) in left.iter_mut().zip(right) {
            let mut out = [0.0; 2];
            let start = if self.fades.0 { self.at } else { FADE };
            let end = if self.fades.1 { BLOCK - 1 - self.at } else { FADE };
            let fade = start.min(end).min(FADE) as f32 / FADE as f32;
            for (i, (side, x)) in self.sides.iter_mut().zip([&mut *l, &mut *r]).enumerate() {
                side.before.push(*x);
                side.input[BLOCK + self.at] = side.before.read(before);
                let y = side.output[self.at] * fade;
                out[i] = chain(&mut side.filters, y);
                side.dry.push(*x);
                *x = 0.0;
            }
            let (mid, away) = ((out[0] + out[1]) * 0.5, (out[0] - out[1]) * 0.5 * width);
            *l = self.sides[0].dry.read(BLOCK) * dry + (mid + away) * wet;
            *r = self.sides[1].dry.read(BLOCK) * dry + (mid - away) * wet;
            self.at += 1;
            if self.at.is_multiple_of(32) {
                let wanted = (self.longest * self.at / BLOCK).max(self.done);
                self.sum_up(self.done, wanted, 1);
                self.done = wanted;
            }
            if self.at == BLOCK {
                self.turn();
                self.sum_up(0, 1, 0);
                self.finish();
                (self.at, self.done) = (0, 1);
                let wanted = self.wanted();
                self.fades = (self.fades.1, wanted.0 != self.used.0);
                self.used = wanted;
            }
        }
    }
}
