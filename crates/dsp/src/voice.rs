use std::ops::Range;

use crate::sample::{Sample, curved};

const HOP: f32 = 0.01;
const LOWEST: f32 = 60.0;
const HIGHEST: f32 = 1100.0;
const WORK_RATE: f32 = 16_000.0;
const DOUBT: f32 = 0.18;
const QUIET: f32 = 0.004;
const SPLIT: f32 = 0.7;
const SHORTEST: usize = 6;
const TURN: usize = 5;
const FADE: f32 = 0.008;
const FAINT: f32 = 0.03;
const ALIKE: f32 = 0.7;
const WIDEST: usize = 12;

#[derive(Debug, Clone, PartialEq)]
pub struct Sung {
    pub from: usize,
    pub to: usize,
    pub key: f32,
    pub wanted: f32,
    pub curve: Vec<f32>,
    pub level: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tune {
    pub notes: Vec<Sung>,
    pub hop: usize,
}

pub fn key_of(hertz: f32) -> f32 {
    69.0 + 12.0 * (hertz / 440.0).log2()
}

pub fn hertz_of(key: f32) -> f32 {
    440.0 * 2f32.powf((key - 69.0) / 12.0)
}

fn mono(sample: &Sample) -> Vec<f32> {
    match &sample.right {
        Some(right) => sample.left.iter().zip(right).map(|(l, r)| (l + r) * 0.5).collect(),
        None => sample.left.clone(),
    }
}

fn pitch_at(sound: &[f32], from: usize, reach: usize, lags: (usize, usize), rate: f32) -> Option<f32> {
    let part = sound.get(from..from + reach + lags.1 + 1)?;
    let mut sums = vec![1.0; lags.1 + 1];
    let mut total = 0.0;
    for lag in 1..=lags.1 {
        let far: f32 = part[..reach].iter().zip(&part[lag..lag + reach]).map(|(a, b)| (a - b) * (a - b)).sum();
        total += far;
        sums[lag] = if total > 0.0 { far * lag as f32 / total } else { 1.0 };
    }
    let mut lag = (lags.0..lags.1).find(|l| sums[*l] < DOUBT)?;
    while lag + 1 < lags.1 && sums[lag + 1] < sums[lag] {
        lag += 1;
    }
    let (a, b, c) = (sums[lag - 1], sums[lag], sums[lag + 1]);
    let bend = a - 2.0 * b + c;
    let exact = lag as f32 + if bend.abs() > 1e-9 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 };
    Some(rate / exact)
}

fn repeats(sound: &[f32], at: usize, period: f32, floor: f32) -> bool {
    let long = period as usize;
    let place = |lag: usize| {
        let (mut both, mut first, mut second) = (0.0, 1e-9, 1e-9);
        for i in at..at + long {
            let (x, y) = (sound.get(i).copied().unwrap_or(0.0), sound.get(i + lag).copied().unwrap_or(0.0));
            both += x * y;
            first += x * x;
            second += y * y;
        }
        (both / f32::sqrt(first * second), f32::sqrt(first / long.max(1) as f32))
    };
    let reach = (long / 25).max(1);
    let found = (long.saturating_sub(reach).max(1)..=long + reach).map(place);
    found.fold(false, |found, (alike, level)| found || (alike > ALIKE && level > floor))
}

fn middle(values: &[f32]) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
}

fn track(sound: &[f32], rate: f32) -> Vec<Option<(f32, f32)>> {
    let thin = (rate / WORK_RATE).floor().max(1.0) as usize;
    let small: Vec<f32> = sound.chunks(thin).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    let work_rate = rate / thin as f32;
    let lags = ((work_rate / HIGHEST) as usize, (work_rate / LOWEST) as usize);
    let reach = lags.1 + lags.1 / 2;
    let hop = (rate * HOP) as usize;
    let turns = sound.len() / hop.max(1);
    let found: Vec<Option<(f32, f32)>> = (0..turns)
        .map(|turn| {
            let center = turn * hop / thin;
            let from = center.saturating_sub((reach + lags.1) / 2);
            let near = small.get(center.saturating_sub(reach / 4)..(center + reach / 4).min(small.len()))?;
            let level = (near.iter().map(|x| x * x).sum::<f32>() / near.len().max(1) as f32).sqrt();
            if level < QUIET {
                return None;
            }
            pitch_at(&small, from, reach, lags, work_rate).map(|hertz| (key_of(hertz), level))
        })
        .collect();
    let smooth = |i: usize| {
        let (_, level) = found[i]?;
        let near: Vec<f32> = found[i.saturating_sub(2)..(i + 3).min(found.len())].iter().flatten().map(|f| f.0).collect();
        Some((middle(&near), level))
    };
    (0..found.len()).map(smooth).collect()
}

impl Tune {
    pub fn find(sample: &Sample) -> Self {
        let sound = mono(sample);
        let hop = ((sample.rate * HOP) as usize).max(1);
        let track = track(&sound, sample.rate);
        let mut notes: Vec<Sung> = Vec::new();
        let mut open: Vec<(f32, f32)> = Vec::new();
        let mut away: Vec<(f32, f32)> = Vec::new();
        let mut close = |open: &mut Vec<(f32, f32)>, end: usize| {
            if open.len() >= SHORTEST {
                let curve: Vec<f32> = open.iter().map(|f| f.0).collect();
                let key = middle(&curve);
                let level = open.iter().map(|f| f.1).fold(0.0, f32::max);
                notes.push(Sung { from: (end - open.len()) * hop, to: end * hop, key, wanted: key, curve, level });
            }
            open.clear();
        };
        for (turn, found) in track.iter().chain([&None]).enumerate() {
            let Some(found) = *found else {
                open.append(&mut away);
                close(&mut open, turn);
                continue;
            };
            let recent: Vec<f32> = open.iter().rev().take(20).map(|f| f.0).collect();
            if open.is_empty() || (found.0 - middle(&recent)).abs() < SPLIT {
                open.append(&mut away);
                open.push(found);
                continue;
            }
            away.push(found);
            if away.len() >= TURN {
                close(&mut open, turn + 1 - away.len());
                open.append(&mut away);
            }
        }
        let mut tune = Self { notes, hop };
        tune.widen(&sound, sample.rate);
        tune
    }

    fn widen(&mut self, sound: &[f32], rate: f32) {
        for index in 0..self.notes.len() {
            let low = index.checked_sub(1).map_or(0, |i| self.notes[i].to);
            let high = self.notes.get(index + 1).map_or(sound.len(), |n| n.from);
            let note = &mut self.notes[index];
            let (first, last) = (note.curve[0], note.curve[note.curve.len() - 1]);
            let floor = note.level * FAINT;
            for _ in 0..WIDEST {
                let from = note.from.saturating_sub(self.hop);
                if from < low || from == note.from || !repeats(sound, from, rate / hertz_of(first), floor) {
                    break;
                }
                note.from = from;
                note.curve.insert(0, first);
            }
            for _ in 0..WIDEST {
                let to = note.to + self.hop;
                if to > high || !repeats(sound, note.to, rate / hertz_of(last), floor) {
                    break;
                }
                note.to = to;
                note.curve.push(last);
            }
        }
    }

    pub fn is_changed(&self, steady: f32) -> bool {
        self.notes.iter().any(|n| (n.wanted - n.key).abs() > 0.005 || steady > 0.0)
    }

    pub fn render(&self, sample: &Sample, steady: f32) -> Sample {
        let sound = mono(sample);
        let mut left = sample.left.clone();
        let mut right = sample.right.clone();
        for note in &self.notes {
            if (note.wanted - note.key).abs() < 0.005 && steady <= 0.0 {
                continue;
            }
            let end = note.to.min(sample.len());
            if note.from >= end {
                continue;
            }
            let marks = note.marks(&sound, note.from..end, self.hop, sample.rate);
            let grains = note.grains(&marks, self.hop, steady);
            put(&mut left, &sample.left, note.from..end, &grains, sample.rate);
            if let (Some(out), Some(side)) = (&mut right, &sample.right) {
                put(out, side, note.from..end, &grains, sample.rate);
            }
        }
        Sample { left, right, rate: sample.rate, font: None }
    }
}

struct Grain {
    from: f32,
    to: f32,
    period: usize,
}

impl Sung {
    fn heard(&self, at: usize, hop: usize) -> f32 {
        let place = at.saturating_sub(self.from) as f32 / hop as f32;
        let index = (place as usize).min(self.curve.len() - 1);
        let next = (index + 1).min(self.curve.len() - 1);
        self.curve[index] + (self.curve[next] - self.curve[index]) * (place - index as f32).clamp(0.0, 1.0)
    }

    fn marks(&self, sound: &[f32], range: Range<usize>, hop: usize, rate: f32) -> Vec<(f32, usize)> {
        let period = |at: usize| ((rate / hertz_of(self.heard(at, hop))) as usize).max(8);
        let first = period(range.start);
        let start = range.start.saturating_sub(first)..(range.start + first).min(sound.len());
        let top = |part: Range<usize>| part.max_by(|a, b| sound[*a].total_cmp(&sound[*b]));
        let Some(mut at) = top(start) else { return Vec::new() };
        let mut marks = vec![(at as f32, period(at))];
        let mut late = 0.0f32;
        while at < range.end {
            let long = period(at);
            let wanted = at + long;
            let from = at;
            let reach = long / 6;
            let score = |to: usize| -> f32 {
                let far = long / 2;
                let get = |i: usize| sound.get(i).copied().unwrap_or(0.0);
                (0..long).step_by(2).map(|i| get((from + i).saturating_sub(far)) * get((to + i).saturating_sub(far))).sum()
            };
            let best = (wanted - reach..=wanted + reach).map(|to| (to, score(to))).max_by(|a, b| a.1.total_cmp(&b.1));
            at = best.filter(|b| b.1 > 0.0).map_or(wanted, |b| b.0);
            let (before, top, after) = (score(at - 1), score(at), score(at + 1));
            let bend = before - 2.0 * top + after;
            late += if bend < 0.0 { (0.5 * (before - after) / bend).clamp(-0.5, 0.5) } else { 0.0 };
            if late.abs() > 0.5 {
                at = (at as f32 + late.signum()) as usize;
                late -= late.signum();
            }
            marks.push((at as f32 + late, period(at)));
        }
        marks
    }

    fn grains(&self, marks: &[(f32, usize)], hop: usize, steady: f32) -> Vec<Grain> {
        let (Some(first), Some(last)) = (marks.first(), marks.last()) else { return Vec::new() };
        let mut grains = Vec::with_capacity(marks.len() * 2);
        let (mut at, mut near) = (first.0, 0);
        while at < last.0 {
            while near + 1 < marks.len() && (marks[near + 1].0 - at).abs() < (marks[near].0 - at).abs() {
                near += 1;
            }
            let (from, period) = marks[near];
            grains.push(Grain { from, to: at, period });
            let heard = self.heard(at as usize, hop);
            let wanted = self.wanted + (heard - self.key) * (1.0 - steady.clamp(0.0, 1.0));
            at += period as f32 * 2f32.powf((heard - wanted) / 12.0);
        }
        grains
    }
}

fn put(out: &mut [f32], side: &[f32], range: Range<usize>, grains: &[Grain], rate: f32) {
    let mut made = vec![0.0; range.len()];
    let mut weight = vec![0.0; range.len()];
    for grain in grains {
        let reach = grain.period as isize;
        let base = grain.to.floor();
        let late = grain.to - base;
        let source = (grain.from - late).floor();
        let part = grain.from - late - source;
        for i in -reach..=reach {
            let Some(to) = (base as isize + i).checked_sub(range.start as isize).and_then(|t| usize::try_from(t).ok()) else { continue };
            if to >= made.len() {
                break;
            }
            let place = (i as f32 - late) / reach as f32;
            if place.abs() >= 1.0 {
                continue;
            }
            let level = 0.5 + 0.5 * (std::f32::consts::PI * place).cos();
            let get = |at: isize| usize::try_from(at).ok().and_then(|at| side.get(at)).copied().unwrap_or(0.0);
            let at = source as isize + i;
            let x = curved([get(at - 1), get(at), get(at + 1), get(at + 2)], part);
            made[to] += x * level;
            weight[to] += level;
        }
    }
    made.iter_mut().zip(&weight).for_each(|(x, weight)| *x /= weight.max(1.0));
    let loud = |part: &[f32]| part.iter().map(|x| x * x).sum::<f32>().sqrt();
    let gain = (loud(&side[range.clone()]) / loud(&made).max(1e-9)).clamp(0.4, 2.5);
    let fade = (rate * FADE).min(range.len() as f32 / 4.0).max(1.0);
    let count = range.len();
    for (i, x) in made.iter().enumerate() {
        let edge = (i.min(count - 1 - i) as f32 / fade).min(1.0);
        let new = x * gain;
        let old = &mut out[range.start + i];
        *old += (new - *old) * edge;
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    fn sing(keys: &[(f32, f32)]) -> Sample {
        let mut out = Vec::new();
        let mut phase = 0.0;
        for &(key, seconds) in keys {
            let count = (seconds * 48_000.0) as usize;
            for i in 0..count {
                let edge = (i.min(count - i) as f32 / 480.0).min(1.0);
                let wave = |n: f32| (TAU * phase * n).sin() / n;
                out.push(if key > 0.0 { (wave(1.0) + wave(2.0) + wave(3.0) + wave(4.0)) * 0.2 * edge } else { 0.0 });
                phase = (phase + hertz_of(key) / 48_000.0).fract();
            }
        }
        Sample::mono(out, 48_000.0)
    }

    #[test]
    fn sung_notes_are_found() {
        let tune = Tune::find(&sing(&[(57.3, 0.5), (0.0, 0.2), (60.0, 0.4), (64.0, 0.4)]));
        let found: Vec<f32> = tune.notes.iter().map(|n| n.key).collect();
        assert_eq!(found.len(), 3, "{found:?}");
        for (key, wanted) in found.iter().zip([57.3, 60.0, 64.0]) {
            assert!((key - wanted).abs() < 0.06, "{key} is not {wanted}");
        }
        assert!((tune.notes[1].from as f32 - 0.7 * 48_000.0).abs() < 1500.0, "{}", tune.notes[1].from);
        assert!((tune.notes[1].to as f32 - 1.1 * 48_000.0).abs() < 2500.0, "{}", tune.notes[1].to);
        assert!(Tune::find(&Sample::mono(vec![0.0; 48_000], 48_000.0)).notes.is_empty());
        assert!(Tune::find(&Sample::mono(Vec::new(), 48_000.0)).notes.is_empty());
    }

    #[test]
    fn a_moved_note_sounds_at_its_new_key_and_the_rest_stays() {
        let sample = sing(&[(52.4, 0.6), (0.0, 0.1), (60.0, 0.6)]);
        for by in [-5.0, -0.4, 0.6, 3.0, 7.0] {
            let mut tune = Tune::find(&sample);
            let old = tune.notes[0].key;
            tune.notes[0].wanted = old + by;
            let new = tune.render(&sample, 0.0);
            assert_eq!(new.len(), sample.len());
            let heard = Tune::find(&new);
            assert_eq!(heard.notes.len(), 2, "{by}: {:?}", heard.notes.iter().map(|n| n.key).collect::<Vec<_>>());
            assert!((heard.notes[0].key - old - by).abs() < 0.12, "{by}: {}", heard.notes[0].key - old);
            assert_eq!(new.left[36_000..], sample.left[36_000..]);
            let loud = |s: &Sample| (s.left[6000..24_000].iter().map(|x| x * x).sum::<f32>() / 18_000.0).sqrt();
            assert!((0.8..1.25).contains(&(loud(&new) / loud(&sample))), "{by}: {}", loud(&new) / loud(&sample));
        }
    }

    #[test]
    fn wobbling_is_taken_out() {
        let mut phase = 0.0;
        let wave = |i: usize| {
            phase += hertz_of(60.0 + 0.5 * (TAU * 5.0 * i as f32 / 48_000.0).sin()) / 48_000.0;
            ((TAU * phase).sin() + (TAU * phase * 2.0f32).sin() * 0.5) * 0.3
        };
        let sample = Sample::mono((0..72_000).map(wave).collect(), 48_000.0);
        let tune = Tune::find(&sample);
        let spread = |t: &Tune| {
            let curve = &t.notes[0].curve[10..t.notes[0].curve.len() - 10];
            curve.iter().copied().fold(f32::MIN, f32::max) - curve.iter().copied().fold(f32::MAX, f32::min)
        };
        assert_eq!(tune.notes.len(), 1);
        assert!(spread(&tune) > 0.7);
        assert!(spread(&Tune::find(&tune.render(&sample, 1.0))) < 0.25, "{}", spread(&Tune::find(&tune.render(&sample, 1.0))));
    }
}
