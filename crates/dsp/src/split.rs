use crate::fft::{Fft, hann};
use crate::sample::Sample;

const LONG: Look = Look { window: 0.34, along: 1.0, across: 30.0 };
const SHORT: Look = Look { window: 0.005, along: 0.2, across: 1500.0 };
const LAPS: usize = 4;

struct Look {
    window: f32,
    along: f32,
    across: f32,
}

struct Frames {
    fft: Fft,
    window: Vec<f32>,
    size: usize,
    hop: usize,
    bins: usize,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Frames {
    fn new(size: usize) -> Self {
        Self {
            fft: Fft::new(size),
            window: hann(size).into_iter().map(f32::sqrt).collect(),
            size,
            hop: size / LAPS,
            bins: size / 2 + 1,
            re: vec![0.0; size],
            im: vec![0.0; size],
        }
    }

    fn turns(&self, length: usize) -> usize {
        length.div_ceil(self.hop) + LAPS - 1
    }

    fn place(&self, turn: usize, i: usize) -> Option<usize> {
        (turn * self.hop + i).checked_sub(self.size - self.hop)
    }

    fn read(&mut self, sound: &[f32], turn: usize) {
        for i in 0..self.size {
            let x = self.place(turn, i).and_then(|at| sound.get(at)).copied().unwrap_or(0.0);
            self.re[i] = x * self.window[i];
        }
        self.im.fill(0.0);
        self.fft.forward(&mut self.re, &mut self.im);
    }
}

fn middles(values: impl Iterator<Item = f32> + Clone, width: usize, mut found: impl FnMut(usize, f32)) {
    let half = width / 2;
    let (Some(first), Some(last)) = (values.clone().next(), values.clone().last()) else { return };
    let place = |sorted: &[f32], x: f32| sorted.partition_point(|y| *y < x);
    let mut sorted = vec![first; half];
    let mut ahead = values.clone().chain(std::iter::repeat(last));
    let mut behind = std::iter::repeat_n(first, half).chain(values.clone());
    for x in ahead.by_ref().take(half) {
        sorted.insert(place(&sorted, x), x);
    }
    for ((at, _), (new, old)) in values.enumerate().zip(ahead.zip(behind.by_ref())) {
        sorted.insert(place(&sorted, new), new);
        found(at, sorted[half]);
        sorted.remove(place(&sorted, old));
    }
}

fn steady_shares(mono: &[f32], frames: &mut Frames, along: usize, across: usize) -> Vec<f32> {
    let (turns, bins) = (frames.turns(mono.len()), frames.bins);
    let mut loud = vec![0.0; turns * bins];
    for (turn, row) in loud.chunks_exact_mut(bins).enumerate() {
        frames.read(mono, turn);
        for (bin, x) in row.iter_mut().enumerate() {
            *x = frames.re[bin].hypot(frames.im[bin]);
        }
    }
    let mut shares = vec![0.0; turns * bins];
    for bin in 0..bins {
        middles(loud[bin..].iter().step_by(bins).copied(), along, |turn, level| shares[turn * bins + bin] = level);
    }
    for (row, shares) in loud.chunks_exact(bins).zip(shares.chunks_exact_mut(bins)) {
        middles(row.iter().copied(), across, |bin, sudden| {
            let (a, b) = (shares[bin] * shares[bin], sudden * sudden);
            shares[bin] = if a + b > 0.0 { a / (a + b) } else { 0.5 };
        });
    }
    shares
}

fn take_steady(sides: &mut [Vec<f32>], rate: f32, look: &Look) {
    let mut frames = Frames::new(((look.window * rate) as usize).next_power_of_two().max(64));
    let odd = |count: f32| (count as usize).max(2) | 1;
    let (along, across) = (odd(look.along * rate / frames.hop as f32), odd(look.across * frames.size as f32 / rate));
    let mut mono = sides[0].clone();
    for side in &sides[1..] {
        mono.iter_mut().zip(side).for_each(|(x, y)| *x += y);
    }
    let shares = steady_shares(&mono, &mut frames, along, across);
    for side in sides {
        let mut steady = vec![0.0; side.len()];
        for (turn, share) in shares.chunks_exact(frames.bins).enumerate() {
            frames.read(side, turn);
            for bin in 0..frames.size {
                let level = share[bin.min(frames.size - bin)];
                frames.re[bin] *= level;
                frames.im[bin] *= level;
            }
            frames.fft.inverse(&mut frames.re, &mut frames.im);
            for i in 0..frames.size {
                if let Some(x) = frames.place(turn, i).and_then(|at| steady.get_mut(at)) {
                    *x += frames.re[i] * frames.window[i] * 0.5;
                }
            }
        }
        side.iter_mut().zip(steady).for_each(|(x, steady)| *x -= steady);
    }
}

pub fn split(sample: &Sample) -> (Sample, Sample) {
    let mut sides: Vec<Vec<f32>> = std::iter::once(&sample.left).chain(&sample.right).cloned().collect();
    take_steady(&mut sides, sample.rate, &LONG);
    take_steady(&mut sides, sample.rate, &SHORT);
    let sound = |mut sides: Vec<Vec<f32>>| {
        let right = (sides.len() > 1).then(|| sides.remove(1));
        Sample { left: sides.remove(0), right, rate: sample.rate, font: None }
    };
    let whole = std::iter::once(&sample.left).chain(&sample.right);
    let steady = whole.zip(&sides).map(|(x, sudden)| x.iter().zip(sudden).map(|(x, y)| x - y).collect()).collect();
    (sound(steady), sound(sides))
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    fn energy(data: &[f32]) -> f32 {
        data.iter().map(|x| x * x).sum::<f32>()
    }

    #[test]
    fn a_tone_and_clicks_are_told_apart() {
        let tone: Vec<f32> = (0..96_000).map(|i| (TAU * 440.0 * i as f32 / 48_000.0).sin() * 0.3).collect();
        let mut clicks = vec![0.0; 96_000];
        for at in (6000..90_000).step_by(12_000) {
            clicks[at] = 0.9;
            clicks[at + 1] = -0.7;
        }
        let mix: Vec<f32> = tone.iter().zip(&clicks).map(|(a, b)| a + b).collect();
        let (steady, sudden) = split(&Sample::mono(mix.clone(), 48_000.0));
        assert!(mix.iter().zip(steady.left.iter().zip(&sudden.left)).all(|(x, (a, b))| (x - a - b).abs() < 1e-5));
        let wrong: Vec<f32> = steady.left.iter().zip(&tone).map(|(a, b)| a - b).collect();
        assert!(energy(&wrong[8000..88_000]) < energy(&tone[8000..88_000]) * 0.02);
        let far: Vec<f32> = sudden.left.iter().zip(&clicks).map(|(a, b)| a - b).collect();
        assert!(energy(&far[8000..88_000]) < energy(&clicks) * 0.35, "{} {}", energy(&far[8000..88_000]), energy(&clicks));
    }
}
