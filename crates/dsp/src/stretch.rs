use std::f32::consts::PI;
use std::ops::RangeInclusive;

use crate::attacks::attacks;
use crate::sample::Sample;

const HOP: f32 = 0.020;
const REACH: f32 = 0.025;
const GAP: f32 = 0.05;
const KEEP: f32 = 0.030;
const THIN: usize = 4;

struct Matcher<'a> {
    sound: &'a [f32],
    hop: usize,
}

impl Matcher<'_> {
    fn likeness(&self, a: usize, b: usize) -> f32 {
        let at = |i: usize| self.sound.get(i).copied().unwrap_or(0.0);
        let (mut both, mut energy) = (0.0, 1e-6);
        for i in (0..self.hop).step_by(THIN) {
            let (x, y) = (at(a + i), at(b + i));
            both += x * y;
            energy += y * y;
        }
        both / energy.sqrt()
    }

    fn best(&self, follows: usize, leads: Option<usize>, wanted: usize, range: RangeInclusive<usize>) -> usize {
        let score = |at: usize| self.likeness(follows, at) + leads.map_or(0.0, |next| self.likeness(next, at + self.hop));
        let pick = |best: (usize, f32), at: usize| {
            let new = score(at);
            if new > best.1 * 1.000_1 + 1e-9 { (at, new) } else { best }
        };
        let (low, high) = range.into_inner();
        let coarse = (low..=high).step_by(3).fold((wanted, score(wanted)), pick);
        let (from, to) = (coarse.0.saturating_sub(2).max(low), (coarse.0 + 2).min(high));
        (from..=to).fold(coarse, pick).0
    }
}

struct Course {
    attacks: Vec<(usize, usize)>,
    factor: f64,
    hop: usize,
    keep: usize,
    length: usize,
}

impl Course {
    fn fixed(&self, start: usize) -> Option<usize> {
        let next = self.attacks.partition_point(|a| a.1 <= start);
        let ahead = self.attacks.get(next).filter(|a| a.1 < start + self.hop * 2);
        let behind = next.checked_sub(1).map(|i| self.attacks[i]).filter(|a| start < a.1 + self.keep);
        ahead.copied().or(behind).map(|(source, out)| (source + start).saturating_sub(out))
    }

    fn free(&self, start: usize) -> (usize, usize, usize) {
        let next = self.attacks.partition_point(|a| a.1 <= start);
        let (low, from) = match next.checked_sub(1).map(|i| self.attacks[i]) {
            Some((source, out)) => (source + self.keep, out + self.keep),
            None => (0, 0),
        };
        let (high, to) = match self.attacks.get(next) {
            Some((source, out)) => (source.saturating_sub(self.hop * 2), out.saturating_sub(self.hop * 2)),
            None => (self.length, (self.length as f64 * self.factor) as usize),
        };
        let high = high.max(low);
        let part = start.saturating_sub(from) as f64 / to.saturating_sub(from).max(1) as f64;
        (low, low + ((high - low) as f64 * part.min(1.0)).round() as usize, high)
    }
}

pub fn stretch(sample: &Sample, factor: f64) -> Sample {
    let factor = factor.clamp(0.05, 20.0);
    let hop = ((sample.rate * HOP) as usize).max(16);
    let reach = (sample.rate * REACH) as usize;
    let length = (sample.len() as f64 * factor).round() as usize;
    let mono: Vec<f32> = match &sample.right {
        Some(right) => sample.left.iter().zip(right).map(|(l, r)| l + r).collect(),
        None => sample.left.clone(),
    };
    let window: Vec<f32> = (0..hop * 2).map(|i| 0.5 - 0.5 * (PI * (i as f32 + 0.5) / hop as f32).cos()).collect();
    let found = attacks(&mono, sample.rate, GAP);
    let course = Course {
        attacks: found.into_iter().map(|at| (at, (at as f64 * factor).round() as usize)).collect(),
        factor,
        hop,
        keep: (sample.rate * KEEP) as usize,
        length: sample.len(),
    };
    let matcher = Matcher { sound: &mono, hop };
    let mut places = Vec::with_capacity(length / hop + 1);
    let mut follows = 0;
    for start in (0..length).step_by(hop) {
        let at = match course.fixed(start) {
            Some(at) => at,
            None if start == 0 => 0,
            None => {
                let (low, wanted, high) = course.free(start);
                let range = wanted.saturating_sub(reach).max(low)..=(wanted + reach).min(high);
                matcher.best(follows, course.fixed(start + hop), wanted, range)
            }
        };
        places.push(at);
        follows = at + hop;
    }
    let join = |side: &[f32]| {
        let mut out = vec![0.0; length + hop * 2];
        for (turn, &from) in places.iter().enumerate() {
            let part = side.get(from..(from + hop * 2).min(side.len())).unwrap_or_default();
            for (i, x) in part.iter().enumerate() {
                let level = if turn == 0 && i < hop { 1.0 } else { window[i] };
                out[turn * hop + i] += x * level;
            }
        }
        out.truncate(length);
        out
    };
    Sample { left: join(&sample.left), right: sample.right.as_deref().map(join), rate: sample.rate, font: None }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    fn turns(data: &[f32]) -> usize {
        data.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
    }

    #[test]
    fn the_length_changes_and_the_pitch_and_level_do_not() {
        for hertz in [55.0, 440.0, 3000.0] {
            let tone: Vec<f32> = (0..48_000).map(|i| (TAU * hertz * i as f32 / 48_000.0).sin() * 0.5).collect();
            let sample = Sample::stereo(tone.clone(), tone.iter().map(|x| -x * 0.5).collect(), 48_000.0);
            for factor in [0.5, 0.8, 1.0, 1.37, 2.0] {
                let new = stretch(&sample, factor);
                assert_eq!(new.len(), (48_000.0 * factor).round() as usize);
                let middle = new.len() / 4..new.len() * 3 / 4;
                let heard = turns(&new.left[middle.clone()]) as f32 * 48_000.0 / middle.len() as f32;
                assert!((heard - hertz).abs() < hertz * 0.03 + 2.5, "{hertz} Hz by {factor}: {heard}");
                let peak = new.left[middle].iter().fold(0.0f32, |a, x| a.max(x.abs()));
                assert!((0.42..0.56).contains(&peak), "{hertz} Hz by {factor}: {peak}");
            }
        }
    }

    #[test]
    fn every_hit_is_heard_once_at_its_new_place() {
        let mut noise = 5u32;
        let hits = [4_800usize, 16_800, 28_800, 34_800, 52_800];
        let mut sound: Vec<f32> = (0..72_000).map(|i| (TAU * 220.0 * i as f32 / 48_000.0).sin() * 0.1).collect();
        for hit in hits {
            for i in 0..4_000 {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                sound[hit + i] += ((noise >> 16) as f32 / 32_768.0 - 1.0) * 0.6 * (-(i as f32) / 600.0).exp();
            }
        }
        for factor in [0.7, 1.25, 1.5, 2.0] {
            let new = stretch(&Sample::mono(sound.clone(), 48_000.0), factor);
            let found = attacks(&new.left, 48_000.0, 0.03);
            let wanted = hits.map(|h| (h as f64 * factor) as usize);
            assert_eq!(found.len(), hits.len(), "by {factor}: {found:?} for {wanted:?}");
            assert!(found.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) < 150), "by {factor}: {found:?} for {wanted:?}");
        }
    }

    #[test]
    fn nothing_changes_at_the_same_length() {
        let noise: Vec<f32> = (0..20_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 8) as f32 / (1 << 24) as f32 - 0.5).collect();
        let new = stretch(&Sample::mono(noise.clone(), 48_000.0), 1.0);
        let far = noise.iter().zip(&new.left).take(18_000).fold(0.0f32, |a, (x, y)| a.max((x - y).abs()));
        assert!(far < 1e-3, "{far}");
        assert!(stretch(&Sample::mono(Vec::new(), 48_000.0), 2.0).is_empty());
    }
}
