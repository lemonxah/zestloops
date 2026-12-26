use std::ops::Range;

use crate::sample::Sample;

const JOIN: f32 = 0.002;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Crop,
    Delete,
    Silence,
    FadeIn,
    FadeOut,
    Normalise,
    Gain(f32),
    Reverse,
    Invert,
    SwapSides,
    Mono,
    WithoutMiddle,
    CentreLine,
    TrimEnds,
}

fn sides(sample: &Sample) -> [&[f32]; 2] {
    [&sample.left, sample.right.as_deref().unwrap_or(&sample.left)]
}

fn like(sample: &Sample, mut change: impl FnMut(&[f32]) -> Vec<f32>) -> Sample {
    Sample { left: change(&sample.left), right: sample.right.as_deref().map(change), rate: sample.rate, font: None }
}

fn inside(sample: &Sample, range: &Range<usize>, mut change: impl FnMut(f32, f32) -> f32) -> Sample {
    let count = range.len().max(1) as f32;
    like(sample, |side| {
        let mut side = side.to_vec();
        for (i, x) in side[range.clone()].iter_mut().enumerate() {
            *x = change(*x, i as f32 / count);
        }
        side
    })
}

fn both(sample: &Sample, range: &Range<usize>, change: impl Fn(f32, f32) -> (f32, f32)) -> Sample {
    let [left, right] = sides(sample);
    let (mut left, mut right) = (left.to_vec(), right.to_vec());
    for i in range.clone() {
        (left[i], right[i]) = change(left[i], right[i]);
    }
    Sample::stereo(left, right, sample.rate)
}

fn joined(parts: &[&[f32]], join: usize) -> Vec<f32> {
    let mut out: Vec<f32> = Vec::with_capacity(parts.iter().map(|p| p.len()).sum());
    for part in parts {
        let count = join.min(out.len()).min(part.len());
        let from = out.len() - count;
        for (i, x) in part[..count].iter().enumerate() {
            let level = (i as f32 + 1.0) / (count as f32 + 1.0);
            out[from + i] = out[from + i] * (1.0 - level) + x * level;
        }
        out.extend_from_slice(&part[count..]);
    }
    out
}

pub fn peak(sample: &Sample, range: &Range<usize>) -> f32 {
    sides(sample).iter().flat_map(|side| &side[range.clone()]).fold(0.0, |a, x| a.max(x.abs()))
}

pub fn part(sample: &Sample, range: Range<usize>) -> Sample {
    let range = range.start.min(sample.len())..range.end.min(sample.len());
    like(sample, |side| side[range.clone()].to_vec())
}

pub fn insert(sample: &Sample, range: Range<usize>, new: &Sample) -> Sample {
    let join = (sample.rate * JOIN) as usize;
    let ratio = new.rate as f64 / sample.rate.max(1.0) as f64;
    let count = (new.len() as f64 / ratio).round() as usize;
    let fitted: Vec<(f32, f32)> = (0..count).map(|i| new.heard(i as f64 * ratio, ratio, None)).collect();
    let is_mono = sample.right.is_none() && new.right.is_none();
    let [left, right] = sides(sample);
    let put = |side: &[f32], pick: fn(&(f32, f32)) -> f32| {
        let middle: Vec<f32> = fitted.iter().map(pick).collect();
        joined(&[&side[..range.start], &middle, &side[range.end..]], join)
    };
    let left = put(left, |x| x.0);
    let right = (!is_mono).then(|| put(right, |x| x.1));
    Sample { left, right, rate: sample.rate, font: None }
}

fn loud_part(sample: &Sample) -> Range<usize> {
    let floor = peak(sample, &(0..sample.len())) * 0.001;
    let [left, right] = sides(sample);
    let heard = |i: &usize| left[*i].abs() > floor || right[*i].abs() > floor;
    let start = (0..sample.len()).find(heard).unwrap_or(0);
    let end = (0..sample.len()).rev().find(heard).map_or(sample.len(), |i| i + 1);
    let edge = (sample.rate * JOIN) as usize;
    start.saturating_sub(edge)..(end + edge).min(sample.len())
}

pub fn change(sample: &Sample, range: Range<usize>, change: Change) -> Sample {
    let end = range.end.min(sample.len());
    let range = range.start.min(end)..end;
    let edge = (sample.rate * JOIN).max(1.0);
    match change {
        Change::Crop => part(sample, range),
        Change::Delete => {
            like(sample, |side| joined(&[&side[..range.start], &side[range.end..]], edge as usize))
        }
        Change::Silence => {
            let count = range.len() as f32;
            inside(sample, &range, |x, at| x * (1.0 - at * count / edge).max(1.0 - (1.0 - at) * count / edge).max(0.0))
        }
        Change::FadeIn => inside(sample, &range, |x, at| x * at),
        Change::FadeOut => inside(sample, &range, |x, at| x * (1.0 - at)),
        Change::Normalise => {
            let gain = 1.0 / peak(sample, &range).max(1e-6);
            if gain > 1e5 { sample.clone() } else { inside(sample, &range, |x, _| x * gain) }
        }
        Change::Gain(decibels) => {
            let gain = 10f32.powf(decibels / 20.0);
            inside(sample, &range, |x, _| x * gain)
        }
        Change::Reverse => like(sample, |side| {
            let mut side = side.to_vec();
            side[range.clone()].reverse();
            side
        }),
        Change::Invert => inside(sample, &range, |x, _| -x),
        Change::SwapSides => both(sample, &range, |l, r| (r, l)),
        Change::Mono => both(sample, &range, |l, r| ((l + r) * 0.5, (l + r) * 0.5)),
        Change::WithoutMiddle => both(sample, &range, |l, r| ((l - r) * 0.5, (r - l) * 0.5)),
        Change::CentreLine => like(sample, |side| {
            let mut side = side.to_vec();
            let part = &mut side[range.clone()];
            let middle = part.iter().map(|x| *x as f64).sum::<f64>() / part.len().max(1) as f64;
            part.iter_mut().for_each(|x| *x -= middle as f32);
            side
        }),
        Change::TrimEnds => part(sample, loud_part(sample)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp() -> Sample {
        Sample::stereo((0..4000).map(|i| i as f32 / 8000.0).collect(), vec![0.25; 4000], 48_000.0)
    }

    #[test]
    fn each_change_touches_only_its_part() {
        let sample = ramp();
        let run = |c| change(&sample, 1000..3000, c);
        assert_eq!(run(Change::Crop).left, sample.left[1000..3000]);
        assert_eq!(run(Change::Delete).len(), 2000 - 96);
        for c in [Change::Silence, Change::FadeIn, Change::FadeOut, Change::Normalise, Change::Gain(6.0), Change::Reverse, Change::Invert, Change::SwapSides, Change::Mono, Change::WithoutMiddle, Change::CentreLine] {
            let new = run(c);
            assert_eq!(new.len(), 4000, "{c:?}");
            assert_eq!(new.left[..1000], sample.left[..1000], "{c:?}");
            assert_eq!(new.left[3000..], sample.left[3000..], "{c:?}");
            assert_ne!(new.left[1000..3000], sample.left[1000..3000], "{c:?}");
        }
        assert_eq!(run(Change::Silence).left[2000], 0.0);
        assert!((peak(&run(Change::Normalise), &(1000..3000)) - 1.0).abs() < 1e-5);
        assert_eq!(run(Change::SwapSides).left[2000], 0.25);
        assert_eq!(change(&run(Change::Reverse), 1000..3000, Change::Reverse).left, sample.left);
        assert_eq!(change(&sample, 9000..9999, Change::Reverse).left, sample.left);
    }

    #[test]
    fn quiet_ends_are_trimmed_and_parts_are_pasted() {
        let mut left = vec![0.0; 10_000];
        left[4000..5000].fill(0.5);
        let short = change(&Sample::mono(left, 48_000.0), 0..10_000, Change::TrimEnds);
        assert_eq!(short.len(), 1000 + 2 * 96);
        let new = insert(&ramp(), 1000..1000, &Sample::mono(vec![0.9; 1000], 24_000.0));
        assert_eq!(new.len(), 4000 + 2000 - 2 * 96);
        assert!((new.left[2000] - 0.9).abs() < 1e-3 && (new.right.unwrap()[2000] - 0.9).abs() < 1e-3);
    }
}
