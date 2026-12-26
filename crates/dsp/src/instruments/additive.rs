use std::f32::consts::TAU;

use crate::common::{Envelope, Glide, SPARE, db_to_gain, decay_factor, free_voice, key_to_hertz, nearest_glide, pan_gains};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Instrument, NoteOn, Scale};

pub const MOST: usize = 64;

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::integer("partials", "Partials", (1.0, MOST as f32), 32.0, ""),
    ParamSpec::linear("tilt", "Tilt", (-18.0, 0.0), -6.0, "dB/oct"),
    ParamSpec::linear("even", "Odd / even", (-100.0, 100.0), 0.0, "%"),
    ParamSpec::percent("stretch", "Stretch", 0.0),
    ParamSpec::new("peak", "Peak", (1.0, 64.0), 8.0, "x", Scale::Log),
    ParamSpec::linear("peak_gain", "Peak level", (-24.0, 24.0), 0.0, "dB"),
    ParamSpec::percent("ripple", "Ripple", 0.0),
    ParamSpec::linear("ripple_size", "Ripple size", (2.0, 16.0), 4.0, "x"),
    ParamSpec::percent("damp", "High damping", 30.0),
    ParamSpec::percent("shimmer", "Shimmer", 0.0),
    ParamSpec::percent("spread", "Spread", 30.0),
    ParamSpec::percent("touch", "Velocity to tone", 40.0),
    ParamSpec::millis("attack", "Attack", 10_000.0, 5.0),
    ParamSpec::millis("decay", "Decay", 20_000.0, 1500.0),
    ParamSpec::percent("sustain", "Sustain", 60.0),
    ParamSpec::millis("release", "Release", 10_000.0, 300.0),
    ParamSpec::linear("volume", "Volume", (-40.0, 6.0), -8.0, "dB"),
];

const PARTIALS: usize = index(PARAMS, "partials");
const TILT: usize = index(PARAMS, "tilt");
const EVEN: usize = index(PARAMS, "even");
const STRETCH: usize = index(PARAMS, "stretch");
const PEAK: usize = index(PARAMS, "peak");
const PEAK_GAIN: usize = index(PARAMS, "peak_gain");
const RIPPLE: usize = index(PARAMS, "ripple");
const RIPPLE_SIZE: usize = index(PARAMS, "ripple_size");
const DAMP: usize = index(PARAMS, "damp");
const SHIMMER: usize = index(PARAMS, "shimmer");
const SPREAD: usize = index(PARAMS, "spread");
const TOUCH: usize = index(PARAMS, "touch");
const ATTACK: usize = index(PARAMS, "attack");
const VOLUME: usize = index(PARAMS, "volume");
const VOICES: usize = 16 + SPARE;
const PART: usize = 32;

#[derive(Clone, Copy)]
struct Voice {
    id: u32,
    glide: Glide,
    envelope: Envelope,
    sin: [f32; MOST],
    cos: [f32; MOST],
    levels: [f32; MOST],
    fades: [f32; MOST],
    velocity: f32,
    pan: (f32, f32),
    age: u64,
}

pub struct Additive {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    voices: Vec<Voice>,
    levels: [f32; MOST],
    stale: bool,
    time: f32,
    age: u64,
}

impl Additive {
    pub fn new(rate: f32) -> Self {
        let voice = Voice {
            id: 0,
            glide: Glide::default(),
            envelope: Envelope::default(),
            sin: [0.0; MOST],
            cos: [1.0; MOST],
            levels: [0.0; MOST],
            fades: [1.0; MOST],
            velocity: 0.0,
            pan: (0.0, 0.0),
            age: 0,
        };
        Self { rate, params: Values::new(PARAMS), voices: vec![voice; VOICES], levels: [0.0; MOST], stale: true, time: 0.0, age: 0 }
    }

    fn set_envelope(params: &Values<{ PARAMS.len() }>, rate: f32, envelope: &mut Envelope) {
        let p = params;
        envelope.set(p.seconds(ATTACK), p.seconds(ATTACK + 1), p.part(ATTACK + 2), p.seconds(ATTACK + 3), rate);
    }

    fn set_levels(&mut self) {
        let p = &self.params;
        let even = p.part(EVEN);
        let mut sum = 0.0;
        for (i, level) in self.levels.iter_mut().enumerate() {
            let h = i as f32 + 1.0;
            let side = if i == 0 { 1.0 } else if i % 2 == 0 { (1.0 - even).min(1.0) } else { (1.0 + even).min(1.0) };
            let near = ((h / p.get(PEAK)).log2().powi(2) * -4.0).exp() * p.get(PEAK_GAIN);
            let ripple = 1.0 - p.part(RIPPLE) * (0.5 - 0.5 * (TAU * i as f32 / p.get(RIPPLE_SIZE)).cos());
            *level = if h > p.get(PARTIALS) { 0.0 } else { db_to_gain(p.get(TILT) * h.log2() + near) * side * ripple };
            sum += *level * *level;
        }
        let scale = 0.5 / sum.sqrt().max(1e-3);
        self.levels.iter_mut().for_each(|l| *l *= scale);
        self.stale = false;
    }
}

impl Instrument for Additive {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.params.set(index, value) {
            self.stale |= index <= RIPPLE_SIZE;
            if (ATTACK..ATTACK + 4).contains(&index) {
                self.voices.iter_mut().for_each(|v| Self::set_envelope(&self.params, self.rate, &mut v.envelope));
            }
        }
    }

    fn note_on(&mut self, note: NoteOn) {
        self.age += 1;
        let Some(voice) = free_voice(&mut self.voices, |v| v.envelope.use_since(v.age), |v| v.envelope.cut()) else { return };
        voice.id = note.id;
        voice.glide = Glide::at(note.key);
        for i in 0..MOST {
            let turn = TAU * ((i * i) as f32 * 0.137).fract();
            (voice.sin[i], voice.cos[i]) = if i == 0 { (0.0, 1.0) } else { turn.sin_cos() };
        }
        (voice.levels, voice.fades) = ([0.0; MOST], [1.0; MOST]);
        voice.envelope = Envelope::default();
        voice.envelope.feel(note.feel);
        Self::set_envelope(&self.params, self.rate, &mut voice.envelope);
        voice.envelope.start();
        (voice.velocity, voice.pan, voice.age) = (note.velocity, pan_gains(note.pan), self.age);
    }

    fn note_off(&mut self, id: u32) {
        self.voices.iter_mut().filter(|v| v.id == id).for_each(|v| v.envelope.release());
    }

    fn slide(&mut self, key: f32, frames: f32) {
        let held = self.voices.iter_mut().filter(|v| v.envelope.is_held()).map(|v| &mut v.glide);
        if let Some(glide) = nearest_glide(held, key) {
            glide.toward(key, frames);
        }
    }

    fn reset(&mut self) {
        self.voices.iter_mut().for_each(|v| v.envelope.cut());
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], _: &Context) {
        if self.stale {
            self.set_levels();
        }
        let p = &self.params;
        let volume = db_to_gain(p.get(VOLUME));
        let count = p.whole(PARTIALS).clamp(1, MOST);
        let (stretch, shimmer, spread) = (p.part(STRETCH).powi(2) * 0.02, p.part(SHIMMER), p.part(SPREAD));
        let (damp, touch) = (p.part(DAMP), p.part(TOUCH));
        for voice in self.voices.iter_mut().filter(|v| v.envelope.is_on()) {
            let mut time = self.time;
            for (l, r) in left.chunks_mut(PART).zip(right.chunks_mut(PART)) {
                let base = key_to_hertz(voice.glide.advance(l.len() as f32)) / self.rate;
                time += l.len() as f32 / self.rate;
                let mut out = [[0.0f32; PART]; 2];
                let part = 1.0 / l.len() as f32;
                for i in 0..count {
                    let h = i as f32 + 1.0;
                    let step = base * h * (1.0 + stretch * (h * h - 1.0) * 0.1).sqrt();
                    let quiet = ((0.47 - step) * 30.0).clamp(0.0, 1.0);
                    if damp > 0.0 && i > 0 {
                        voice.fades[i] *= decay_factor(12.0 / (1.0 + h * damp * damp * 12.0), self.rate / l.len() as f32);
                    }
                    let soft = (1.0 - touch * (1.0 - voice.velocity) * (i as f32 / 16.0).min(1.0)).max(0.0);
                    let wave = 1.0 + shimmer * 0.9 * (time * (0.7 + i as f32 * 0.37).rem_euclid(3.1) * TAU + h).sin();
                    let wanted = self.levels[i] * quiet * voice.fades[i] * soft * wave;
                    let (from, slope) = (voice.levels[i], (wanted - voice.levels[i]) * part);
                    voice.levels[i] = wanted;
                    if from < 1e-6 && wanted < 1e-6 {
                        continue;
                    }
                    let (sin, cos) = (TAU * step.min(0.5)).sin_cos();
                    let pan = pan_gains(if i == 0 { 0.0 } else { spread * if i % 2 == 0 { 1.0 } else { -1.0 } });
                    let (mut s, mut c, mut level) = (voice.sin[i], voice.cos[i], from);
                    for n in 0..l.len() {
                        out[0][n] += s * level * pan.0;
                        out[1][n] += s * level * pan.1;
                        level += slope;
                        (s, c) = (s * cos + c * sin, c * cos - s * sin);
                    }
                    let fix = 1.5 - 0.5 * (s * s + c * c);
                    (voice.sin[i], voice.cos[i]) = (s * fix, c * fix);
                }
                for n in 0..l.len() {
                    let gain = voice.envelope.next() * voice.velocity * volume;
                    l[n] += out[0][n] * gain * voice.pan.0;
                    r[n] += out[1][n] * gain * voice.pan.1;
                }
            }
        }
        self.time = (self.time + left.len() as f32 / self.rate) % 1000.0;
    }
}
