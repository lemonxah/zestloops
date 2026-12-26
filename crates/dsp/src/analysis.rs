use std::f64::consts::{PI, SQRT_2};

use crate::fft::{Fft, hann};

pub const SPECTRUM: usize = 4096;
pub const SILENCE: f32 = -120.0;

pub struct Spectrum {
    fft: Fft,
    window: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Default for Spectrum {
    fn default() -> Self {
        Self { fft: Fft::new(SPECTRUM), window: hann(SPECTRUM), re: vec![0.0; SPECTRUM], im: vec![0.0; SPECTRUM] }
    }
}

impl Spectrum {
    pub fn read(&mut self, sound: &[f32]) -> Vec<f32> {
        self.re.fill(0.0);
        self.im.fill(0.0);
        for ((to, from), window) in self.re.iter_mut().zip(sound).zip(&self.window) {
            *to = from * window;
        }
        self.fft.forward(&mut self.re, &mut self.im);
        let scale = 4.0 / SPECTRUM as f32;
        let bins = self.re.iter().zip(&self.im).take(SPECTRUM / 2);
        bins.map(|(re, im)| decibels((re * re + im * im).sqrt() * scale)).collect()
    }
}

pub fn decibels(level: f32) -> f32 {
    if level > 1e-6 { 20.0 * level.log10() } else { SILENCE }
}

pub fn bands(bins: &[f32], rate: f32, count: usize) -> Vec<f32> {
    let width = rate / SPECTRUM as f32;
    let edge = |i: usize| 20.0 * 1000f32.powf(i as f32 / count as f32) / width;
    let at = |place: f32| {
        let low = (place as usize).min(bins.len() - 1);
        let high = (low + 1).min(bins.len() - 1);
        bins[low] + (bins[high] - bins[low]) * (place - low as f32).clamp(0.0, 1.0)
    };
    let band = |i: usize| {
        let (from, to) = (edge(i), edge(i + 1));
        let inside = (from.ceil() as usize).min(bins.len())..(to.ceil() as usize).min(bins.len());
        if to.min(bins.len() as f32) <= from { SILENCE } else { inside.map(|i| bins[i]).fold(at((from + to) / 2.0), f32::max) }
    };
    (0..count).map(band).collect()
}

#[derive(Clone, Copy, Default)]
struct Stage {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Stage {
    fn shelf(rate: f64) -> Self {
        let k = (PI * 1_681.974_450_955_533 / rate).tan();
        let (q, high) = (0.707_175_236_955_419_6, 10f64.powf(3.999_843_853_973_347 / 20.0));
        let band = high.powf(0.499_666_774_154_541_6);
        let a0 = 1.0 + k / q + k * k;
        Self {
            b: [(high + band * k / q + k * k) / a0, 2.0 * (k * k - high) / a0, (high - band * k / q + k * k) / a0],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            ..Self::default()
        }
    }

    fn cut(rate: f64) -> Self {
        let k = (PI * 38.135_470_876_024_44 / rate).tan();
        let q = 0.500_327_037_323_877_3;
        let a0 = 1.0 + k / q + k * k;
        Self { b: [1.0, -2.0, 1.0], a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0], ..Self::default() }
    }

    fn next(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1] - self.a[0] * self.y[0] - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

const PHASES: usize = 4;
const REACH: usize = 12;

struct TruePeak {
    taps: [[f32; REACH]; PHASES],
    held: [f32; REACH],
    at: usize,
}

impl TruePeak {
    fn new() -> Self {
        let tap = |phase: usize, i: usize| {
            let x = i as f64 - (REACH / 2) as f64 + 1.0 - phase as f64 / PHASES as f64;
            let window = (PI * x / (REACH as f64 + 1.0)).cos().powi(2);
            let sinc = if x.abs() < 1e-9 { 1.0 } else { (PI * x).sin() / (PI * x) };
            (sinc * window) as f32
        };
        let mut taps = [[0.0; REACH]; PHASES];
        for (phase, taps) in taps.iter_mut().enumerate() {
            taps.iter_mut().enumerate().for_each(|(i, t)| *t = tap(phase, i));
            let sum: f32 = taps.iter().sum();
            taps.iter_mut().for_each(|t| *t /= sum);
        }
        Self { taps, held: [0.0; REACH], at: 0 }
    }

    fn next(&mut self, x: f32) -> f32 {
        self.held[self.at] = x;
        self.at = (self.at + 1) % REACH;
        let held = |i: usize| self.held[(self.at + i) % REACH];
        let one = |taps: &[f32; REACH]| taps.iter().enumerate().map(|(i, t)| t * held(i)).sum::<f32>().abs();
        self.taps.iter().map(one).fold(0.0, f32::max)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub momentary: f32,
    pub short: f32,
    pub whole: f32,
    pub range: f32,
    pub peak: f32,
}

pub struct Loudness {
    stages: [[Stage; 2]; 2],
    peaks: [TruePeak; 2],
    hop: usize,
    count: usize,
    sum: f64,
    hops: Vec<f64>,
    peak: f32,
}

fn lufs(energy: f64) -> f32 {
    if energy > 1e-12 { (-0.691 + 10.0 * energy.log10()) as f32 } else { SILENCE }
}

fn mean(list: &[f64]) -> f64 {
    if list.is_empty() { 0.0 } else { list.iter().sum::<f64>() / list.len() as f64 }
}

impl Loudness {
    pub fn new(rate: f32) -> Self {
        let rate = rate as f64;
        let one = [Stage::shelf(rate), Stage::cut(rate)];
        Self {
            stages: [one, one],
            peaks: [TruePeak::new(), TruePeak::new()],
            hop: (rate / 10.0) as usize,
            count: 0,
            sum: 0.0,
            hops: Vec::new(),
            peak: 0.0,
        }
    }

    pub fn push(&mut self, left: f32, right: f32) {
        for (side, x) in [left, right].into_iter().enumerate() {
            self.peak = self.peak.max(self.peaks[side].next(x));
            let [shelf, cut] = &mut self.stages[side];
            let y = cut.next(shelf.next(x as f64));
            self.sum += y * y;
        }
        self.count += 1;
        if self.count == self.hop {
            self.hops.push(self.sum / self.hop as f64);
            (self.count, self.sum) = (0, 0.0);
        }
    }

    pub fn reading(&self) -> Reading {
        let last = |count: usize| lufs(mean(&self.hops[self.hops.len().saturating_sub(count)..]));
        let gated = |width: usize, below: f64| {
            let blocks: Vec<f64> = self.hops.windows(width).map(mean).filter(|e| lufs(*e) > -70.0).collect();
            let gate = mean(&blocks) * 10f64.powf(-below / 10.0);
            blocks.into_iter().filter(|e| *e > gate).collect::<Vec<f64>>()
        };
        let mut wide = gated(30, 20.0);
        wide.sort_by(f64::total_cmp);
        let part = |at: f64| wide.get(((wide.len().max(1) - 1) as f64 * at).round() as usize).map_or(SILENCE, |e| lufs(*e));
        Reading {
            momentary: last(4),
            short: last(30),
            whole: lufs(mean(&gated(4, 10.0))),
            range: part(0.95) - part(0.10),
            peak: decibels(self.peak),
        }
    }
}

pub fn correlation(left: &[f32], right: &[f32]) -> f32 {
    let sum = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
    let level = (sum(left, left) * sum(right, right)).sqrt();
    if level > 1e-9 { sum(left, right) / level } else { 0.0 }
}

pub fn stereo_point(left: f32, right: f32) -> (f32, f32) {
    let turn = SQRT_2 as f32 / 2.0;
    ((right - left) * turn, (left + right) * turn)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    fn tone(hertz: f32, level: f32, count: usize) -> Vec<f32> {
        (0..count).map(|i| (i as f64 * hertz as f64 / RATE as f64 * std::f64::consts::TAU).sin() as f32 * level).collect()
    }

    #[test]
    fn a_tone_has_its_level_at_its_frequency() {
        let bins = Spectrum::default().read(&tone(1000.0, 0.5, SPECTRUM));
        let (at, top) = bins.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        assert!((at as f32 * RATE / SPECTRUM as f32 - 1000.0).abs() < 12.0 && (top + 6.0).abs() < 1.5, "{at} {top}");
        let bands = bands(&bins, RATE, 200);
        let loudest = (0..200).max_by(|a, b| bands[*a].total_cmp(&bands[*b])).unwrap();
        let hertz = 20.0 * 1000f32.powf(loudest as f32 / 200.0);
        assert!((900.0..1100.0).contains(&hertz) && bands[20] < -60.0, "{hertz}");
    }

    #[test]
    fn a_reference_tone_measures_minus_23() {
        let mut loudness = Loudness::new(RATE);
        for x in tone(1000.0, 10f32.powf(-23.0 / 20.0), 48_000 * 5) {
            loudness.push(x, x);
        }
        let r = loudness.reading();
        assert!([r.momentary, r.short, r.whole].iter().all(|l| (l + 23.0).abs() < 0.1), "{r:?}");
        assert!((r.peak + 23.0).abs() < 0.2 && r.range < 0.1, "{r:?}");
        (0..48_000 * 10).for_each(|_| loudness.push(0.0, 0.0));
        let r = loudness.reading();
        assert!((r.whole + 23.0).abs() < 0.3 && r.momentary < -100.0, "{r:?}");
    }

    #[test]
    fn peaks_between_the_samples_are_found() {
        let mut loudness = Loudness::new(RATE);
        for i in 0..4800 {
            let x = (i as f32 * std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_4).sin();
            loudness.push(x, 0.0);
        }
        assert!(loudness.reading().peak > -0.6, "{:?}", loudness.reading());
    }

    #[test]
    fn correlation_tells_mono_from_opposite() {
        let a = tone(300.0, 0.4, 4000);
        let b: Vec<f32> = a.iter().map(|x| -x).collect();
        assert!(correlation(&a, &a) > 0.99 && correlation(&a, &b) < -0.99);
    }
}
