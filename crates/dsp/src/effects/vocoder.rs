use crate::common::{Biquad, Coefficients, Noise, OnePole, chain, decay_factor, key_to_hertz, wrap};
use crate::params::{ParamSpec, Values, index};
use crate::waves::{Waves, level_of, waves};
use crate::{Context, Effect};

const MOST: usize = 24;
const CHORDS: [[f32; 3]; 4] = [[0.0, 0.0, 0.0], [0.0, 4.0, 7.0], [0.0, 3.0, 7.0], [0.0, 7.0, 12.0]];

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("carrier", "Carrier", &["Other track", "Saw", "Pulse", "Noise"], 1),
    ParamSpec::integer("key", "Key", (24.0, 84.0), 45.0, ""),
    ParamSpec::choice("chord", "Chord", &["One note", "Major", "Minor", "Fifth"], 2),
    ParamSpec::integer("bands", "Bands", (4.0, MOST as f32), 16.0, ""),
    ParamSpec::linear("shift", "Shift", (-12.0, 12.0), 0.0, "st"),
    ParamSpec::linear("attack", "Attack", (0.5, 50.0), 3.0, "ms"),
    ParamSpec::linear("release", "Release", (5.0, 500.0), 40.0, "ms"),
    ParamSpec::percent("breath", "Consonants", 25.0),
    ParamSpec::linear("gain", "Level", (-24.0, 24.0), 0.0, "dB"),
    ParamSpec::percent("mix", "Mix", 100.0),
];

const CARRIER: usize = index(PARAMS, "carrier");
const KEY: usize = index(PARAMS, "key");
const CHORD: usize = index(PARAMS, "chord");
const BANDS: usize = index(PARAMS, "bands");
const SHIFT: usize = index(PARAMS, "shift");
const ATTACK: usize = index(PARAMS, "attack");
const RELEASE: usize = index(PARAMS, "release");
const BREATH: usize = index(PARAMS, "breath");
const GAIN: usize = index(PARAMS, "gain");
const MIX: usize = index(PARAMS, "mix");

#[derive(Clone, Copy, Default)]
struct Band {
    voice: [Biquad; 2],
    left: [Biquad; 2],
    right: [Biquad; 2],
    level: f32,
}

pub struct Vocoder {
    rate: f32,
    waves: &'static Waves,
    params: Values<{ PARAMS.len() }>,
    bands: [Band; MOST],
    phases: [f32; 3],
    noise: Noise,
    high: OnePole,
}

impl Vocoder {
    pub fn new(rate: f32) -> Self {
        let mut new = Self {
            rate,
            waves: waves(),
            params: Values::new(PARAMS),
            bands: [Band::default(); MOST],
            phases: [0.0, 0.33, 0.71],
            noise: Noise::default(),
            high: OnePole::default(),
        };
        new.set_bands();
        new
    }

    fn set_bands(&mut self) {
        let count = self.params.whole(BANDS).clamp(4, MOST);
        let (low, high) = (90.0f32, 9000.0f32.min(self.rate * 0.4));
        let ratio = (high / low).powf(1.0 / (count - 1) as f32);
        let q = 1.3 / (ratio.sqrt() - 1.0 / ratio.sqrt());
        let shift = 2f32.powf(self.params.get(SHIFT) / 12.0);
        for (i, band) in self.bands[..count].iter_mut().enumerate() {
            let hertz = low * ratio.powi(i as i32);
            let voice = Coefficients::band_pass(hertz, q, self.rate);
            let carrier = Coefficients::band_pass(hertz * shift, q, self.rate);
            band.voice.iter_mut().for_each(|f| f.coefficients = voice);
            band.left.iter_mut().chain(&mut band.right).for_each(|f| f.coefficients = carrier);
        }
        self.high.set(5000.0, self.rate);
    }
}

impl Effect for Vocoder {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.params.set(index, value) && (index == BANDS || index == SHIFT) {
            self.set_bands();
        }
    }

    fn reset(&mut self) {
        for band in &mut self.bands {
            band.voice.iter_mut().chain(&mut band.left).chain(&mut band.right).for_each(Biquad::reset);
            band.level = 0.0;
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>, _: &Context) {
        let p = &self.params;
        let count = p.whole(BANDS).clamp(4, MOST);
        let (attack, release) = (decay_factor(p.seconds(ATTACK), self.rate), decay_factor(p.seconds(RELEASE), self.rate));
        let (mix, breath) = (p.part(MIX), p.part(BREATH));
        let gain = crate::common::db_to_gain(p.get(GAIN)) * 14.0;
        let carrier = p.whole(CARRIER);
        let steps = CHORDS[p.whole(CHORD)].map(|n| (key_to_hertz(p.get(KEY) + n) / self.rate).min(0.4));
        let voices = if p.whole(CHORD) == 0 { 1 } else { 3 };
        for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
            let voice = (*l + *r) * 0.5;
            let mut own = 0.0;
            for (phase, step) in self.phases[..voices].iter_mut().zip(steps) {
                *phase = wrap(*phase + step);
                let level = level_of(step);
                let saw = -self.waves.saw(level, *phase);
                let other = wrap(*phase + 0.3);
                own += if carrier == 2 { (saw + self.waves.saw(level, other)) * 0.7 } else { saw };
            }
            own *= 0.3;
            let noise = self.noise.next();
            let source = match (carrier, key) {
                (0, Some((a, b))) => (a[i], b[i]),
                (0, None) => (0.0, 0.0),
                (3, _) => (noise * 0.4, noise * 0.4),
                _ => (own + noise * 0.01, own + noise * 0.01),
            };
            let mut out = (0.0, 0.0);
            for band in &mut self.bands[..count] {
                let x = chain(&mut band.voice, voice).abs();
                let keep = if x > band.level { attack } else { release };
                band.level = x + (band.level - x) * keep;
                out.0 += chain(&mut band.left, source.0) * band.level;
                out.1 += chain(&mut band.right, source.1) * band.level;
            }
            let hiss = (voice - self.high.low(voice)) * breath;
            *l += (out.0 * gain + hiss - *l) * mix;
            *r += (out.1 * gain + hiss - *r) * mix;
        }
    }
}
