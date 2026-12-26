use std::f64::consts::PI;
use std::sync::OnceLock;

const SIDE: usize = 16;
const PLACES: usize = 512;
const PER_OCTAVE: usize = 6;
const OCTAVES: usize = 4;
const SHARP: f64 = 8.5;
const LANES: usize = 8;
const WINDOW: usize = 4096;

pub type Loop = Option<(usize, usize)>;

struct Filter {
    taps: usize,
    places: usize,
    rows: Vec<f32>,
}

fn bessel(x: f64) -> f64 {
    let mut term = 1.0;
    (1..30).fold(1.0, |sum, k| {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum + term
    })
}

impl Filter {
    fn new(step: f64, window: &[f64]) -> Self {
        let side = ((SIDE as f64 * step / LANES as f64 * 2.0).ceil() as usize * LANES) / 2;
        let (taps, places) = (side * 2, (PLACES as f64 / step).ceil() as usize);
        let mut rows = Vec::with_capacity((places + 1) * taps);
        for place in 0..=places {
            let first = rows.len();
            rows.extend((0..taps).map(|tap| {
                let distance = (tap as f64 - (side - 1) as f64 - place as f64 / places as f64).abs();
                let at = distance / side as f64 * WINDOW as f64;
                let i = (at as usize).min(WINDOW - 1);
                let level = window[i] + (window[i + 1] - window[i]) * (at - i as f64).min(1.0);
                let turn = PI * distance / step;
                (if turn < 1e-9 { level } else { turn.sin() / turn * level }) as f32
            }));
            let sum: f32 = rows[first..].iter().sum();
            rows[first..].iter_mut().for_each(|w| *w /= sum);
        }
        Self { taps, places, rows }
    }
}

fn filters() -> &'static [Filter] {
    static FILTERS: OnceLock<Vec<Filter>> = OnceLock::new();
    FILTERS.get_or_init(|| {
        let shape = |x: f64| bessel(SHARP * (1.0 - x * x).max(0.0).sqrt()) / bessel(SHARP);
        let window: Vec<f64> = (0..=WINDOW).map(|i| if i == WINDOW { 0.0 } else { shape(i as f64 / WINDOW as f64) }).collect();
        (0..=OCTAVES * PER_OCTAVE).map(|i| Filter::new(2f64.powf(i as f64 / PER_OCTAVE as f64), &window)).collect()
    })
}

pub fn prepare() {
    filters();
}

pub struct Reader {
    first: i64,
    rows: (&'static [f32], &'static [f32]),
    x: f32,
}

impl Reader {
    pub fn new(position: f64, step: f64) -> Self {
        let filters = filters();
        let level = if step > 1.0 { ((step as f32).log2() * PER_OCTAVE as f32).round() as usize } else { 0 };
        let filter = &filters[level.min(filters.len() - 1)];
        let whole = position.floor();
        let place = (position - whole) * filter.places as f64;
        let row = (place as usize).min(filter.places - 1);
        let rows = &filter.rows[row * filter.taps..(row + 2) * filter.taps];
        Self { first: whole as i64 - (filter.taps as i64 / 2 - 1), rows: rows.split_at(filter.taps), x: (place - row as f64) as f32 }
    }

    pub fn read(&self, data: &[f32], looped: Loop) -> f32 {
        let (a, b) = self.rows;
        let last = self.first + a.len() as i64;
        let ends = looped.map_or(data.len(), |l| l.1.min(data.len()));
        if self.first >= 0 && last <= ends as i64 {
            let part = &data[self.first as usize..last as usize];
            let mut sums = [0.0f32; LANES];
            for ((x, a), b) in part.as_chunks::<LANES>().0.iter().zip(a.as_chunks::<LANES>().0).zip(b.as_chunks::<LANES>().0) {
                for lane in 0..LANES {
                    sums[lane] += x[lane] * (a[lane] + (b[lane] - a[lane]) * self.x);
                }
            }
            return sums.iter().sum();
        }
        let place = |i: i64| match looped {
            Some((from, to)) if to > from && (i < 0 || i >= to as i64) => from as i64 + (i - from as i64).rem_euclid((to - from) as i64),
            _ => i,
        };
        let at = |i: i64| usize::try_from(place(i)).ok().and_then(|i| data.get(i)).copied().unwrap_or(0.0);
        a.iter().zip(b).enumerate().map(|(tap, (a, b))| (a + (b - a) * self.x) * at(self.first + tap as i64)).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(turns: f64, count: usize) -> Vec<f32> {
        (0..count).map(|i| (i as f64 * turns * 2.0 * PI).sin() as f32).collect()
    }

    #[test]
    fn a_tone_is_read_between_its_values() {
        for (turns, step) in [(0.01, 0.3), (0.2, 0.77), (0.35, 0.9), (0.1, 2.0), (0.02, 7.5)] {
            let data = tone(turns, 4000);
            let wrong = (0..200).map(|i| 1000.0 + i as f64 * step).map(|at| {
                let wanted = (at * turns * 2.0 * PI).sin() as f32;
                (Reader::new(at, step).read(&data, None) - wanted).abs()
            });
            let worst = wrong.fold(0.0, f32::max);
            assert!(worst < 2e-3, "{turns} by {step}: {worst}");
        }
    }

    #[test]
    fn a_tone_above_the_limit_is_removed() {
        for (turns, step) in [(0.4, 2.0), (0.2, 4.0), (0.45, 1.5), (0.09, 10.0)] {
            let data = tone(turns, 8000);
            let loudest = (0..200).map(|i| Reader::new(2000.0 + i as f64 * step, step).read(&data, None).abs()).fold(0.0, f32::max);
            assert!(loudest < 1e-3, "{turns} by {step}: {loudest}");
        }
    }

    #[test]
    fn a_loop_has_no_seam() {
        let data = tone(1.0 / 100.0, 100);
        for i in 0..400 {
            let at = i as f64 * 0.25;
            let wanted = (at / 100.0 * 2.0 * PI).sin() as f32;
            assert!((Reader::new(at, 0.25).read(&data, Some((0, 100))) - wanted).abs() < 1e-3, "{at}");
        }
        assert_eq!(Reader::new(3.0, 1.0).read(&[0.0, 0.0, 0.0, 1.0], None), 1.0);
    }
}
