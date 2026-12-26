use std::f32::consts::TAU;

use crate::common::{Biquad, Coefficients, Glide, Noise, decay_factor, nearest_glide, pan_gains, wrap};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Instrument, NoteOn};

pub const TYPES: &[&str] = &["Kick", "Snare", "Clap", "Hat", "Tom", "Rim", "Cowbell", "Cymbal"];

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("type", "Type", TYPES, 0),
    ParamSpec::linear("tune", "Tune", (-24.0, 24.0), 0.0, "st"),
    ParamSpec::percent("decay", "Decay", 50.0),
    ParamSpec::percent("tone", "Tone", 50.0),
    ParamSpec::percent("snap", "Snap", 50.0),
    ParamSpec::percent("drive", "Drive", 15.0),
];

const TYPE: usize = index(PARAMS, "type");
const TUNE: usize = index(PARAMS, "tune");
const DECAY: usize = index(PARAMS, "decay");
const TONE: usize = index(PARAMS, "tone");
const SNAP: usize = index(PARAMS, "snap");
const DRIVE: usize = index(PARAMS, "drive");
const VOICES: usize = 8;
const PART: usize = 16;
const METAL: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];
const CLAPS: [f32; 4] = [0.0, 0.011, 0.022, 0.031];

#[derive(Clone, Copy, Default)]
struct Voice {
    on: bool,
    cut: bool,
    kind: usize,
    time: f32,
    level: f32,
    key: Glide,
    ratio: f32,
    amp: f32,
    amp_keep: f32,
    bend: f32,
    bend_keep: f32,
    phases: [f32; 6],
    noise: Noise,
    filters: [Biquad; 2],
    gains: (f32, f32),
}

fn ratio_of(key: f32) -> f32 {
    2f32.powf((key - 60.0) / 12.0)
}

pub struct Drum {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    voices: [Voice; VOICES],
    next: usize,
}

impl Drum {
    pub fn new(rate: f32) -> Self {
        Self { rate, params: Values::new(PARAMS), voices: [Voice::default(); VOICES], next: 0 }
    }
}

impl Voice {
    fn oscillator(&mut self, index: usize, hertz: f32, rate: f32) -> f32 {
        self.phases[index] = wrap(self.phases[index] + hertz * self.ratio / rate);
        self.phases[index]
    }

    fn sine(&mut self, index: usize, hertz: f32, rate: f32) -> f32 {
        (self.oscillator(index, hertz, rate) * TAU).sin()
    }

    fn square(&mut self, index: usize, hertz: f32, rate: f32) -> f32 {
        if self.oscillator(index, hertz, rate) < 0.5 { 1.0 } else { -1.0 }
    }

    fn filtered(&mut self, x: f32) -> f32 {
        let first = self.filters[0].next(x);
        self.filters[1].next(first)
    }

    fn sample(&mut self, tone: f32, snap: f32, rate: f32) -> f32 {
        let (amp, bend) = (self.amp, self.bend);
        match self.kind {
            0 => {
                let body = self.sine(0, 46.0 + bend * (90.0 + 260.0 * snap), rate);
                let click = self.noise.next() * bend.powi(6) * snap * 0.35;
                let warm = body + (body * (1.0 + 3.0 * tone)).tanh() * tone * 0.5;
                (warm / (1.0 + tone * 0.35) + click) * amp
            }
            1 => {
                let body = self.sine(0, 178.0 + 60.0 * bend, rate) + 0.6 * self.sine(1, 331.0 + 90.0 * bend, rate);
                let noise = self.noise.next();
                let noise = self.filtered(noise);
                body * bend * (1.0 - tone) * 0.9 + noise * amp * (0.5 + tone * 0.9) + noise * bend.powi(4) * snap
            }
            2 => {
                let burst = CLAPS
                    .iter()
                    .filter(|start| self.time >= **start)
                    .map(|start| (-(self.time - start) * (260.0 - 120.0 * snap)).exp())
                    .fold(0.0, f32::max);
                let tail = if self.time > CLAPS[3] { amp } else { 0.0 };
                let noise = self.noise.next();
                self.filtered(noise) * (burst * 0.9 + tail * 0.7) * 2.6
            }
            3 | 7 => {
                let mut metal = 0.0;
                for (i, hertz) in METAL.iter().enumerate() {
                    metal += self.square(i, hertz * 1.6, rate);
                }
                let mix = metal / 6.0 * (1.0 - tone * 0.7) + self.noise.next() * tone * 0.7;
                self.filtered(mix) * (amp + bend.powi(4) * snap * 0.6) * 1.5
            }
            4 => {
                let body = self.sine(0, 92.0 + bend * 70.0 * (0.4 + snap), rate);
                let noise = self.noise.next();
                (body + self.filtered(noise) * tone * 0.25 * bend) * amp
            }
            5 => {
                let body = self.sine(0, 1720.0, rate) * 0.6 + self.sine(1, 510.0 + 500.0 * tone, rate) * 0.7;
                (body + self.noise.next() * snap * bend.powi(4)) * amp
            }
            _ => {
                let pair = self.square(0, 540.0, rate) + self.square(1, 800.0 + 30.0 * tone, rate);
                self.filtered(pair * 0.5) * (amp * 0.8 + bend.powi(3) * snap) * 1.4
            }
        }
    }
}

impl Instrument for Drum {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn note_on(&mut self, note: NoteOn) {
        let rate = self.rate;
        let kind = self.params.whole(TYPE);
        let decay = self.params.part(DECAY);
        let tone = self.params.part(TONE);
        for voice in &mut self.voices {
            voice.cut = true;
        }
        let key = note.key + self.params.get(TUNE);
        let ratio = ratio_of(key);
        let length = [0.7, 0.32, 0.3, 0.16, 0.6, 0.07, 0.35, 1.6][kind] * 2f32.powf((decay - 0.5) * 4.0);
        let bend = [0.028, 0.06, 0.02, 0.012, 0.09, 0.004, 0.03, 0.02][kind];
        let high = |hertz: f32| Coefficients::high_pass(hertz * ratio, 0.75, rate);
        let band = |hertz: f32, q: f32| Coefficients::band_pass(hertz * ratio, q, rate);
        let coefficients = match kind {
            1 => [high(900.0 + 1600.0 * tone), Coefficients::low_pass(9000.0, 0.7, rate)],
            2 => [band(1050.0 + 700.0 * tone, 1.6), high(500.0)],
            3 => [high(6500.0 + 2500.0 * tone), high(6000.0)],
            7 => [high(3800.0 + 2500.0 * tone), high(3000.0)],
            4 => [band(500.0, 0.8), Coefficients::default()],
            _ => [band(850.0, 1.1), Coefficients::default()],
        };
        let (left, right) = pan_gains(note.pan);
        let mut voice = Voice {
            on: true,
            kind,
            level: 1.0,
            key: Glide::at(key),
            ratio,
            amp: 1.0,
            amp_keep: decay_factor(length / 4.0, rate),
            bend: 1.0,
            bend_keep: decay_factor(bend, rate),
            gains: (left * note.velocity, right * note.velocity),
            ..Voice::default()
        };
        for (filter, coefficients) in voice.filters.iter_mut().zip(coefficients) {
            filter.coefficients = coefficients;
        }
        self.voices[self.next] = voice;
        self.next = (self.next + 1) % VOICES;
    }

    fn note_off(&mut self, _: u32) {}

    fn slide(&mut self, key: f32, frames: f32) {
        let key = key + self.params.get(TUNE);
        let held = self.voices.iter_mut().filter(|v| v.on && !v.cut).map(|v| &mut v.key);
        if let Some(glide) = nearest_glide(held, key) {
            glide.toward(key, frames);
        }
    }

    fn reset(&mut self) {
        self.voices.iter_mut().for_each(|v| v.cut = true);
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], _: &Context) {
        let (tone, snap) = (self.params.part(TONE), self.params.part(SNAP));
        let drive = 1.0 + self.params.part(DRIVE) * 9.0;
        let trim = 1.0 / drive.sqrt();
        let fade = 1.0 / (0.003 * self.rate);
        for voice in self.voices.iter_mut().filter(|v| v.on) {
            for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
                if i % PART == 0 {
                    voice.ratio = ratio_of(voice.key.advance(PART as f32));
                }
                let x = (voice.sample(tone, snap, self.rate) * drive).tanh() * trim * voice.level;
                *l += x * voice.gains.0;
                *r += x * voice.gains.1;
                voice.time += 1.0 / self.rate;
                voice.amp *= voice.amp_keep;
                voice.bend *= voice.bend_keep;
                if voice.cut {
                    voice.level -= fade;
                }
                if voice.level <= 0.0 || (voice.amp < 1e-4 && voice.time > 0.05) {
                    voice.on = false;
                    break;
                }
            }
        }
    }
}
