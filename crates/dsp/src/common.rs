use std::f32::consts::{PI, TAU};

use crate::Feel;
use crate::sample::curved;

pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

pub fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.max(1e-6).log10()
}

pub fn key_to_hertz(key: f32) -> f32 {
    440.0 * 2f32.powf((key - 69.0) / 12.0)
}

pub fn pan_gains(pan: f32) -> (f32, f32) {
    let pan = pan.clamp(-1.0, 1.0);
    ((1.0 - pan).min(1.0), (1.0 + pan).min(1.0))
}

pub fn decay_factor(seconds: f32, rate: f32) -> f32 {
    (-1.0 / (seconds.max(1e-5) * rate)).exp()
}

#[derive(Debug, Clone, Copy)]
pub struct Smooth {
    value: f32,
    target: f32,
    keep: f32,
}

impl Smooth {
    pub fn new(value: f32, rate: f32) -> Self {
        Self { value, target: value, keep: decay_factor(0.005, rate) }
    }

    pub fn set(&mut self, target: f32) {
        self.target = target;
    }

    pub fn with_time(self, seconds: f32, rate: f32) -> Self {
        Self { keep: decay_factor(seconds, rate), ..self }
    }

    pub fn snap(&mut self) {
        self.value = self.target;
    }

    pub fn next(&mut self) -> f32 {
        self.value = self.target + (self.value - self.target) * self.keep;
        self.value
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < 1e-5
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Noise(u32);

impl Default for Noise {
    fn default() -> Self {
        Self(0x9e37_79b9)
    }
}

impl Noise {
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coefficients {
    b: [f32; 3],
    a: [f32; 2],
}

impl Default for Coefficients {
    fn default() -> Self {
        Self { b: [1.0, 0.0, 0.0], a: [0.0, 0.0] }
    }
}

impl Coefficients {
    fn new(b: [f32; 3], a: [f32; 3]) -> Self {
        Self { b: b.map(|v| v / a[0]), a: [a[1] / a[0], a[2] / a[0]] }
    }

    fn angle(hertz: f32, rate: f32) -> (f32, f32) {
        let w = TAU * hertz.clamp(1.0, rate * 0.49) / rate;
        (w.sin(), w.cos())
    }

    pub fn low_pass(hertz: f32, q: f32, rate: f32) -> Self {
        let (sin, cos) = Self::angle(hertz, rate);
        let alpha = sin / (2.0 * q);
        Self::new([(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
    }

    pub fn high_pass(hertz: f32, q: f32, rate: f32) -> Self {
        let (sin, cos) = Self::angle(hertz, rate);
        let alpha = sin / (2.0 * q);
        Self::new([(1.0 + cos) / 2.0, -1.0 - cos, (1.0 + cos) / 2.0], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
    }

    pub fn band_pass(hertz: f32, q: f32, rate: f32) -> Self {
        let (sin, cos) = Self::angle(hertz, rate);
        let alpha = sin / (2.0 * q);
        Self::new([alpha, 0.0, -alpha], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
    }

    pub fn peak(hertz: f32, q: f32, db: f32, rate: f32) -> Self {
        let (sin, cos) = Self::angle(hertz, rate);
        let alpha = sin / (2.0 * q);
        let a = 10f32.powf(db / 40.0);
        Self::new([1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a], [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a])
    }

    fn shelf(hertz: f32, db: f32, rate: f32, side: f32) -> Self {
        let (sin, cos) = Self::angle(hertz, rate);
        let cos = cos * side;
        let a = 10f32.powf(db / 40.0);
        let root = 2.0 * a.sqrt() * sin * std::f32::consts::FRAC_1_SQRT_2;
        let (up, down) = (a + 1.0, a - 1.0);
        Self::new(
            [a * (up - down * cos + root), 2.0 * side * a * (down - up * cos), a * (up - down * cos - root)],
            [up + down * cos + root, -2.0 * side * (down + up * cos), up + down * cos - root],
        )
    }

    pub fn low_shelf(hertz: f32, db: f32, rate: f32) -> Self {
        Self::shelf(hertz, db, rate, 1.0)
    }

    pub fn high_shelf(hertz: f32, db: f32, rate: f32) -> Self {
        Self::shelf(hertz, db, rate, -1.0)
    }

    pub fn gain_at(&self, hertz: f32, rate: f32) -> f32 {
        let w = TAU * hertz / rate;
        let part = |c: [f32; 3]| {
            let re = c[0] + c[1] * w.cos() + c[2] * (2.0 * w).cos();
            let im = c[1] * w.sin() + c[2] * (2.0 * w).sin();
            (re * re + im * im).sqrt()
        };
        part(self.b) / part([1.0, self.a[0], self.a[1]]).max(1e-9)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Biquad {
    pub coefficients: Coefficients,
    state: [f32; 2],
}

impl Biquad {
    pub fn next(&mut self, x: f32) -> f32 {
        let Coefficients { b, a } = self.coefficients;
        let y = b[0] * x + self.state[0];
        self.state[0] = b[1] * x - a[0] * y + self.state[1];
        self.state[1] = b[2] * x - a[1] * y;
        y
    }

    pub fn reset(&mut self) {
        self.state = [0.0; 2];
    }
}

pub fn chain(filters: &mut [Biquad], x: f32) -> f32 {
    filters.iter_mut().fold(x, |x, f| f.next(x))
}

pub const SPARE: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Use {
    pub on: bool,
    pub full: bool,
    pub held: bool,
    pub age: u64,
}

pub fn free_voice<V>(voices: &mut [V], state: impl Fn(&V) -> Use, cut: impl Fn(&mut V)) -> Option<&mut V> {
    let playing = |v: &V| state(v).on && state(v).full;
    if voices.iter().filter(|v| playing(v)).count() + SPARE >= voices.len()
        && let Some(oldest) = voices.iter_mut().filter(|v| playing(v)).min_by_key(|v| state(v))
    {
        cut(oldest);
    }
    voices.iter_mut().min_by_key(|v| state(v))
}

const FINER: usize = 4;

#[derive(Debug, Clone, Copy, Default)]
pub struct Finer {
    up: [Biquad; 4],
    down: [Biquad; 4],
}

impl Finer {
    pub fn set(&mut self, rate: f32) {
        for (i, q) in [0.5098, 0.6013, 0.9, 2.5629].into_iter().enumerate() {
            let c = Coefficients::low_pass(rate * 0.43, q, rate * FINER as f32);
            (self.up[i].coefficients, self.down[i].coefficients) = (c, c);
        }
    }

    pub fn next(&mut self, x: f32, shape: impl Fn(f32) -> f32) -> f32 {
        let mut out = 0.0;
        for turn in 0..FINER {
            let x = chain(&mut self.up, if turn == 0 { x * FINER as f32 } else { 0.0 });
            out = chain(&mut self.down, shape(x));
        }
        out
    }

    pub fn reset(&mut self) {
        self.up.iter_mut().chain(&mut self.down).for_each(Biquad::reset);
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Svf {
    g: f32,
    k: f32,
    s1: f32,
    s2: f32,
}

impl Svf {
    pub fn set(&mut self, hertz: f32, q: f32, rate: f32) {
        self.g = (PI * hertz.clamp(10.0, rate * 0.45) / rate).tan();
        self.k = 1.0 / q.max(0.3);
    }

    pub fn next(&mut self, x: f32) -> (f32, f32, f32) {
        let high = (x - (self.k + self.g) * self.s1 - self.s2) / (1.0 + self.g * (self.g + self.k));
        let band = self.g * high + self.s1;
        self.s1 = self.g * high + band;
        let low = self.g * band + self.s2;
        self.s2 = self.g * band + low;
        (low, band, high)
    }

    pub fn reset(&mut self) {
        (self.s1, self.s2) = (0.0, 0.0);
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct OnePole {
    mix: f32,
    state: f32,
}

impl OnePole {
    pub fn set(&mut self, hertz: f32, rate: f32) {
        self.mix = 1.0 - (-TAU * hertz.min(rate * 0.49) / rate).exp();
    }

    pub fn low(&mut self, x: f32) -> f32 {
        self.state += (x - self.state) * self.mix;
        self.state
    }

    pub fn reset(&mut self) {
        self.state = 0.0;
    }
}

#[derive(Debug, Clone)]
pub struct DelayLine {
    data: Vec<f32>,
    write: usize,
}

impl DelayLine {
    pub fn new(max: usize) -> Self {
        Self { data: vec![0.0; (max + 4).next_power_of_two()], write: 0 }
    }

    pub fn push(&mut self, x: f32) {
        self.write = (self.write + 1) & (self.data.len() - 1);
        self.data[self.write] = x;
    }

    pub fn read(&self, delay: usize) -> f32 {
        self.data[(self.write + self.data.len() - delay) & (self.data.len() - 1)]
    }

    pub fn read_between(&self, delay: f32) -> f32 {
        let delay = delay.clamp(0.0, self.data.len() as f32 - 3.0);
        let whole = delay as usize;
        let x = delay - whole as f32;
        curved([self.read(whole.saturating_sub(1)), self.read(whole), self.read(whole + 1), self.read(whole + 2)], x)
    }

    pub fn reset(&mut self) {
        self.data.fill(0.0);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Stage {
    #[default]
    Off,
    Attack,
    Decay,
    Release,
    Cut,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Envelope {
    stage: Stage,
    level: f32,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    cut: f32,
    longer: f32,
}

impl Envelope {
    pub fn set(&mut self, attack: f32, decay: f32, sustain: f32, release: f32, rate: f32) {
        self.attack = 1.0 / (attack * rate).max(1.0);
        self.decay = decay_factor(decay / 4.0, rate);
        self.sustain = sustain;
        self.release = decay_factor((release * (self.longer * 3.0).exp2()).max(0.001) / 5.0, rate);
        self.cut = 1.0 / (0.004 * rate);
    }

    pub fn feel(&mut self, feel: Feel) {
        self.longer = feel.release;
    }

    pub fn start(&mut self) {
        self.level = 0.0;
        self.stage = Stage::Attack;
    }

    pub fn release(&mut self) {
        if !matches!(self.stage, Stage::Off | Stage::Cut) {
            self.stage = Stage::Release;
        }
    }

    pub fn cut(&mut self) {
        if self.stage != Stage::Off {
            self.stage = Stage::Cut;
        }
    }

    pub fn stop(&mut self) {
        (self.stage, self.level) = (Stage::Off, 0.0);
    }

    pub fn is_on(&self) -> bool {
        self.stage != Stage::Off
    }

    pub fn is_held(&self) -> bool {
        matches!(self.stage, Stage::Attack | Stage::Decay)
    }

    pub fn use_since(&self, age: u64) -> Use {
        Use { on: self.is_on(), full: self.stage != Stage::Cut, held: self.is_held(), age }
    }

    pub fn level(&self) -> f32 {
        self.level
    }

    pub fn next(&mut self) -> f32 {
        match self.stage {
            Stage::Off => {}
            Stage::Attack => {
                self.level += self.attack;
                if self.level >= 1.0 {
                    (self.level, self.stage) = (1.0, Stage::Decay);
                }
            }
            Stage::Decay => {
                self.level = self.sustain + (self.level - self.sustain) * self.decay;
                if self.sustain <= 0.0 && self.level < 1e-4 {
                    self.stop();
                }
            }
            Stage::Release => {
                self.level *= self.release;
                if self.level < 1e-4 {
                    self.stop();
                }
            }
            Stage::Cut => {
                self.level -= self.cut;
                if self.level <= 0.0 {
                    self.stop();
                }
            }
        }
        self.level
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Glide {
    now: f32,
    to: f32,
    step: f32,
}

impl Glide {
    pub const fn at(key: f32) -> Self {
        Self { now: key, to: key, step: 0.0 }
    }

    pub fn now(&self) -> f32 {
        self.now
    }

    pub fn is_moving(&self) -> bool {
        self.now != self.to
    }

    pub fn toward(&mut self, key: f32, frames: f32) {
        (self.to, self.step) = (key, (key - self.now) / frames.max(1.0));
    }

    pub fn advance(&mut self, frames: f32) -> f32 {
        let key = self.now;
        if self.now != self.to {
            let next = self.now + self.step * frames;
            self.now = if (self.to - next) * self.step > 0.0 { next } else { self.to };
        }
        key
    }
}

pub fn nearest_glide<'a>(glides: impl Iterator<Item = &'a mut Glide>, key: f32) -> Option<&'a mut Glide> {
    glides.min_by(|a, b| (a.to - key).abs().total_cmp(&(b.to - key).abs()))
}

pub fn wrap(phase: f32) -> f32 {
    phase - phase.floor()
}

pub fn flush_denormals() {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        let mut state: u32 = 0;
        std::arch::asm!("stmxcsr [{}]", in(reg) &mut state, options(nostack));
        state |= 0x8040;
        std::arch::asm!("ldmxcsr [{}]", in(reg) &state, options(nostack, readonly));
    }
    #[cfg(target_arch = "aarch64")]
    unsafe {
        let mut state: u64;
        std::arch::asm!("mrs {}, fpcr", out(reg) state);
        state |= 1 << 24;
        std::arch::asm!("msr fpcr, {}", in(reg) state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_pass_and_stop_what_they_should() {
        let rate = 48_000.0;
        let low = Coefficients::low_pass(1000.0, 0.707, rate);
        assert!((low.gain_at(50.0, rate) - 1.0).abs() < 0.01 && low.gain_at(10_000.0, rate) < 0.02);
        let high = Coefficients::high_pass(1000.0, 0.707, rate);
        assert!(high.gain_at(50.0, rate) < 0.01 && (high.gain_at(10_000.0, rate) - 1.0).abs() < 0.02);
        let peak = Coefficients::peak(1000.0, 1.0, 6.0, rate);
        assert!((gain_to_db(peak.gain_at(1000.0, rate)) - 6.0).abs() < 0.05);
        let shelf = Coefficients::low_shelf(200.0, -12.0, rate);
        assert!((gain_to_db(shelf.gain_at(20.0, rate)) + 12.0).abs() < 0.3);
        assert!(gain_to_db(shelf.gain_at(5000.0, rate)).abs() < 0.1);
        let shelf = Coefficients::high_shelf(5000.0, 9.0, rate);
        assert!((gain_to_db(shelf.gain_at(18_000.0, rate)) - 9.0).abs() < 0.4);
        assert!(gain_to_db(shelf.gain_at(100.0, rate)).abs() < 0.1);
    }

    #[test]
    fn an_envelope_rises_holds_and_ends() {
        let mut e = Envelope::default();
        e.set(0.01, 0.05, 0.5, 0.05, 1000.0);
        e.start();
        assert!((0..10).map(|_| e.next()).last().unwrap() >= 0.999);
        for _ in 0..500 {
            e.next();
        }
        assert!((e.level() - 0.5).abs() < 0.01 && e.is_held());
        e.release();
        for _ in 0..200 {
            e.next();
        }
        assert!(!e.is_on());
    }

    #[test]
    fn a_delay_line_reads_between_samples() {
        let mut d = DelayLine::new(16);
        for i in 0..40 {
            d.push(i as f32);
        }
        assert_eq!((d.read(0), d.read(10)), (39.0, 29.0));
        assert!((d.read_between(2.5) - 36.5).abs() < 1e-4);
    }
}
