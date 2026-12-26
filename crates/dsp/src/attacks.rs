use crate::fft::{Fft, hann};

const SIZE: usize = 512;
const HOP: usize = 128;
const BANDS: usize = 24;
const LOWEST: f32 = 60.0;
const HIGHEST: f32 = 14_000.0;
const BACK: usize = 3;
const RISE: f32 = 2.5;
const QUIET: f32 = 1e-5;
const BLOCK: usize = 32;

fn band_levels(sound: &[f32], rate: f32) -> Vec<[f32; BANDS]> {
    let (fft, window) = (Fft::new(SIZE), hann(SIZE));
    let edge = |band: usize| {
        let hertz = LOWEST * (HIGHEST / LOWEST).powf(band as f32 / BANDS as f32);
        ((hertz * SIZE as f32 / rate) as usize).min(SIZE / 2)
    };
    let edges: Vec<usize> = (0..=BANDS).map(edge).collect();
    let (mut re, mut im) = (vec![0.0; SIZE], vec![0.0; SIZE]);
    let mut found: Vec<[f32; BANDS]> = Vec::with_capacity(sound.len() / HOP + 1);
    for middle in (0..sound.len()).step_by(HOP) {
        for (i, (re, level)) in re.iter_mut().zip(&window).enumerate() {
            let at = (middle + i).checked_sub(SIZE / 2);
            *re = at.and_then(|at| sound.get(at)).copied().unwrap_or(0.0) * level;
        }
        im.fill(0.0);
        fft.forward(&mut re, &mut im);
        found.push(std::array::from_fn(|band| {
            let bins = edges[band]..edges[band + 1].max(edges[band] + 1);
            bins.map(|bin| re[bin] * re[bin] + im[bin] * im[bin]).sum()
        }));
    }
    let floor = found.iter().flatten().fold(0.0f32, |a, x| a.max(*x)) * QUIET + 1e-12;
    found.iter_mut().flatten().for_each(|x| *x = 10.0 * (*x + floor).log10());
    found
}

fn start_of(sound: &[f32], from: usize, to: usize) -> usize {
    let energy = |at: usize| {
        let part = sound.get(at.saturating_sub(1)..(at + BLOCK).min(sound.len())).unwrap_or_default();
        part.windows(2).map(|w| (w[1] - w[0]) * (w[1] - w[0])).sum::<f32>()
    };
    let floor = (from..to).step_by(BLOCK).map(energy).fold(0.0, f32::max) * 1e-3 + 1e-9;
    let jump = |at: usize| (energy(at) + energy(at + BLOCK)) / (energy(at.saturating_sub(BLOCK)) + energy(at.saturating_sub(BLOCK * 2)) + floor);
    let places = (from..to).step_by(BLOCK / 4).map(|at| (at, jump(at)));
    places.max_by(|a, b| a.1.total_cmp(&b.1)).map_or(from, |p| p.0)
}

pub fn attacks(sound: &[f32], rate: f32, gap: f32) -> Vec<usize> {
    let levels = band_levels(sound, rate);
    let rise = |t: usize| {
        let before = |band: usize| if t < BACK { levels[0][band].min(-120.0) } else { levels[t - BACK][band].max(levels[t - BACK + 1][band]) };
        (0..BANDS).map(|band| (levels[t][band] - before(band)).max(0.0)).sum::<f32>() / BANDS as f32
    };
    let rises: Vec<f32> = (0..levels.len()).map(rise).collect();
    let frames = |seconds: f32| (seconds * rate / HOP as f32) as usize;
    let (near, wide) = (frames(gap).max(1), frames(0.1));
    let mut found = Vec::new();
    let whole = rises.len().saturating_sub(SIZE / 2 / HOP + 1);
    for (t, &level) in rises.iter().enumerate().take(whole).skip(BACK) {
        let around = |reach: usize| &rises[t.saturating_sub(reach)..(t + reach + 1).min(rises.len())];
        let is_top = around(near / 2).iter().all(|x| *x <= level);
        let usual = around(wide).iter().sum::<f32>() / around(wide).len() as f32;
        if level > RISE && level > usual * 1.8 && is_top {
            let at = start_of(sound, (t - BACK) * HOP, (t + 1) * HOP);
            if found.last().is_none_or(|last| at > last + (gap * rate) as usize) {
                found.push(at);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_are_found_and_slow_swells_are_not() {
        let mut noise = 7u32;
        let mut sound: Vec<f32> = (0..96_000).map(|i| (i as f32 * 0.03).sin() * 0.1 * (i as f32 / 48_000.0).min(1.0)).collect();
        let hits = [9_600, 21_600, 33_600, 60_000];
        for hit in hits {
            for i in 0..6_000 {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                sound[hit + i] += ((noise >> 16) as f32 / 32_768.0 - 1.0) * 0.4 * (-(i as f32) / 1_500.0).exp();
            }
        }
        let found = attacks(&sound, 48_000.0, 0.05);
        assert_eq!(found.len(), hits.len(), "{found:?}");
        assert!(found.iter().zip(hits).all(|(a, b)| a.abs_diff(b) < 100), "{found:?}");
        assert!(attacks(&[], 48_000.0, 0.05).is_empty());
    }
}
