use crate::Sample;
use crate::common::OnePole;

const SLOWEST: f64 = 60.0;
const FASTEST: f64 = 200.0;
const USUAL: f64 = 118.0;
const HOPS: f64 = 250.0;
const LONGEST: f64 = 90.0;
const COMB: [(usize, f64); 4] = [(1, 1.0), (2, 0.5), (4, 0.4), (8, 0.3)];

type Rises = [Vec<f32>; 3];

fn onsets(sound: &Sample) -> (Rises, f64) {
    let rate = sound.rate as f64;
    let hop = (rate / HOPS).round().max(1.0) as usize;
    let frames = sound.left.len().min((LONGEST * rate) as usize);
    let mut low = OnePole::default();
    let mut middle = OnePole::default();
    low.set(180.0, sound.rate);
    middle.set(2_500.0, sound.rate);
    let mut last = [0.0f32; 3];
    let mut found = Rises::default();
    let right = sound.right.as_ref();
    for start in (0..frames).step_by(hop) {
        let mut power = [0.0f32; 3];
        let end = (start + hop).min(frames);
        for i in start..end {
            let x = right.map_or(sound.left[i], |r| (sound.left[i] + r[i]) * 0.5);
            let (a, b) = (low.low(x), middle.low(x));
            for (sum, x) in power.iter_mut().zip([a, b - a, x - b]) {
                *sum += x * x;
            }
        }
        for ((power, last), found) in power.into_iter().zip(&mut last).zip(&mut found) {
            let level = (1.0 + 300.0 * (power / hop as f32).sqrt()).ln();
            found.push((level - *last).max(0.0));
            *last = *last * 0.6 + level * 0.4;
        }
    }
    for band in &mut found {
        let mean = band.iter().sum::<f32>() / band.len().max(1) as f32;
        band.iter_mut().for_each(|x| *x = (*x - mean).max(0.0));
    }
    (found, rate / hop as f64)
}

fn alike(rises: &[f32], lag: f64) -> f64 {
    let whole = lag as usize;
    let part = (lag - whole as f64) as f32;
    let count = rises.len().saturating_sub(whole + 1);
    if count == 0 {
        return 0.0;
    }
    let sum: f32 = (0..count).map(|i| rises[i] * (rises[i + whole] * (1.0 - part) + rises[i + whole + 1] * part)).sum();
    sum as f64 / count as f64
}

pub fn tempo(sound: &Sample) -> Option<f64> {
    let (rises, per_second) = onsets(sound);
    let count = rises[0].len();
    if count < (per_second * 1.5) as usize || rises.iter().flatten().all(|x| *x <= 0.0) {
        return None;
    }
    let same = |lag: f64| rises.iter().map(|band| alike(band, lag)).sum::<f64>();
    let score = |bpm: f64| {
        let lag = 60.0 / bpm * per_second;
        let taps = COMB.iter().filter(|(n, _)| lag * *n as f64 * 1.3 < count as f64);
        let (sum, weight) = taps.fold((0.0, 0.0), |(s, w), (n, amount)| (s + same(lag * *n as f64) * amount, w + amount));
        let far = (bpm / USUAL).log2();
        if weight > 0.0 { sum / weight * (-0.5 * (far / 0.8).powi(2)).exp() } else { 0.0 }
    };
    let best = |from: f64, to: f64, step: f64| {
        let count = ((to - from) / step).round() as usize;
        (0..=count).map(|i| from + i as f64 * step).map(|bpm| (score(bpm), bpm)).max_by(|a, b| a.0.total_cmp(&b.0))
    };
    let (level, rough) = best(SLOWEST, FASTEST, 0.5)?;
    if level <= 0.0 {
        return None;
    }
    best(rough - 0.6, rough + 0.6, 0.02).map(|found| found.1)
}

pub fn closest(bpm: f64, to: f64) -> f64 {
    let far = |bpm: &f64| (bpm / to).log2().abs();
    [bpm, bpm * 2.0, bpm / 2.0].into_iter().min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(bpm)
}

pub fn loop_beats(seconds: f64, bpm: f64) -> Option<u32> {
    let beats = seconds * bpm / 60.0;
    let whole = [4.0, 2.0, 1.0].into_iter().map(|unit| (beats / unit).round() * unit);
    whole.into_iter().find(|n| *n >= 1.0 && (beats / n - 1.0).abs() < 0.03).map(|n| n as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn beat(bpm: f64, seconds: f64, off_beats: bool) -> Sample {
        let rate = 44_100.0;
        let mut data = vec![0.0f32; (seconds * rate) as usize];
        let half = 30.0 / bpm * rate;
        let mut noise = 1u32;
        for hit in 0..(seconds * rate / half) as usize {
            let start = (hit as f64 * half) as usize;
            let (hertz, level) = if hit % 2 == 0 { (60.0, 0.8) } else { (0.0, if off_beats { 0.2 } else { 0.0 }) };
            for i in 0..4000.min(data.len() - start) {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let sound = if hertz > 0.0 { (i as f32 / 44_100.0 * hertz * std::f32::consts::TAU).sin() } else { (noise >> 16) as f32 / 32_768.0 - 1.0 };
                data[start + i] += sound * level * (-(i as f32) / 900.0).exp();
            }
        }
        Sample::mono(data, 44_100.0)
    }

    #[test]
    fn the_tempo_of_a_beat_is_found() {
        for (bpm, seconds) in [(92.0, 12.0), (120.0, 8.0), (128.0, 7.5), (140.5, 20.0), (174.0, 10.0)] {
            let found = tempo(&beat(bpm, seconds, true)).unwrap();
            let near = |bpm: f64| (found / bpm - 1.0).abs() < 0.006;
            assert!(near(bpm) || near(bpm / 2.0) && bpm > 160.0, "{bpm}: {found}");
            assert!((closest(found, bpm) / bpm - 1.0).abs() < 0.006);
        }
        assert_eq!(tempo(&Sample::mono(vec![0.0; 100_000], 44_100.0)), None);
        assert_eq!((loop_beats(8.0, 120.3), loop_beats(1.0, 60.0), loop_beats(7.0, 95.0)), (Some(16), Some(1), Some(11)));
    }
}
