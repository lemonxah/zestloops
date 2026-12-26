use std::f64::consts::PI;
use std::sync::OnceLock;

use crate::common::wrap;
use crate::fft::Fft;
use crate::sample::curved;

const MOST: usize = 1024;
const STEPS: f32 = 3.0;
const LEVELS: usize = 31;
const SMALLEST: usize = 256;

struct Level {
    size: usize,
    data: Vec<f32>,
}

pub struct Waves {
    saw: Vec<Level>,
    triangle: Vec<Level>,
}

fn harmonics(level: usize) -> usize {
    ((MOST as f32 / 2f32.powf(level as f32 / STEPS)) as usize).max(1)
}

impl Level {
    fn new(count: usize, sine: impl Fn(usize) -> f64, cosine: impl Fn(usize) -> f64) -> Self {
        let size = (count * 8).next_power_of_two().max(SMALLEST);
        let (mut re, mut im) = (vec![0.0f32; size], vec![0.0f32; size]);
        for h in 1..=count {
            let half = size as f64 / 2.0;
            let (a, b) = ((cosine(h) * half) as f32, (sine(h) * half) as f32);
            (re[h], im[h], re[size - h], im[size - h]) = (a, -b, a, b);
        }
        Fft::new(size).inverse(&mut re, &mut im);
        let mut data = Vec::with_capacity(size + 3);
        data.push(re[size - 1]);
        data.extend_from_slice(&re);
        data.extend_from_slice(&re[..2]);
        Self { size, data }
    }

    fn read(&self, phase: f32) -> f32 {
        let place = phase * self.size as f32;
        let i = (place as usize).min(self.size - 1);
        curved([self.data[i], self.data[i + 1], self.data[i + 2], self.data[i + 3]], place - i as f32)
    }
}

pub fn waves() -> &'static Waves {
    static WAVES: OnceLock<Waves> = OnceLock::new();
    WAVES.get_or_init(|| {
        let none = |_: usize| 0.0;
        let odd = |h: usize| if h % 2 == 1 { -8.0 / (PI * h as f64).powi(2) } else { 0.0 };
        Waves {
            saw: (0..LEVELS).map(|l| Level::new(harmonics(l), |h| -2.0 / (PI * h as f64), none)).collect(),
            triangle: (0..LEVELS).map(|l| Level::new(harmonics(l), none, odd)).collect(),
        }
    })
}

pub fn level_of(step: f32) -> usize {
    let level = (STEPS * (MOST as f32 * step.max(1e-9) * 2.0).log2()).ceil();
    (level.max(0.0) as usize).min(LEVELS - 1)
}

impl Waves {
    pub fn saw(&self, level: usize, phase: f32) -> f32 {
        self.saw[level].read(phase)
    }

    pub fn pulse(&self, level: usize, phase: f32, width: f32) -> f32 {
        self.saw(level, wrap(phase + 1.0 - width)) - self.saw(level, phase)
    }

    pub fn triangle(&self, level: usize, phase: f32) -> f32 {
        self.triangle[level].read(phase)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_waves_have_their_shape() {
        let waves = waves();
        for phase in [0.1f32, 0.3, 0.45, 0.6, 0.85] {
            assert!((waves.saw(0, phase) - (2.0 * phase - 1.0)).abs() < 0.01);
            assert!((waves.triangle(0, phase) - (1.0 - 4.0 * (phase - 0.5).abs())).abs() < 0.01);
            let pulse = if phase < 0.4 { 1.2 } else { -0.8 };
            assert!((waves.pulse(0, phase, 0.4) - pulse).abs() < 0.02, "{phase}");
        }
    }

    #[test]
    fn no_harmonic_is_above_the_limit() {
        for hertz in [20.0f32, 55.0, 440.0, 1234.0, 5000.0, 15_000.0, 21_000.0] {
            let step = hertz / 48_000.0;
            let count = harmonics(level_of(step));
            assert!(count as f32 * step <= 0.5, "{hertz}: {count}");
            assert!(count == MOST || (count + 1) as f32 * step > 0.35, "{hertz}: {count}");
        }
    }
}
