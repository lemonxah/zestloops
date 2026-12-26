use std::f32::consts::TAU;

use crate::common::{Envelope, Glide, Noise, SPARE, Svf, free_voice, key_to_hertz, nearest_glide, pan_gains, wrap};
use crate::params::{ParamSpec, Values, index};
use crate::waves::{Waves, level_of, waves};
use crate::{Context, Feel, Instrument, NoteOn};

const WAVES: &[&str] = &["Saw", "Square", "Triangle", "Sine"];

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("wave_a", "Wave A", WAVES, 0),
    ParamSpec::choice("wave_b", "Wave B", WAVES, 1),
    ParamSpec::integer("octave_b", "Octave B", (-3.0, 3.0), 0.0, "oct"),
    ParamSpec::linear("tune_b", "Tune B", (-12.0, 12.0), 0.08, "st"),
    ParamSpec::percent("mix", "A / B", 35.0),
    ParamSpec::percent("width", "Pulse width", 50.0),
    ParamSpec::percent("sub", "Sub", 0.0),
    ParamSpec::percent("noise", "Noise", 0.0),
    ParamSpec::integer("unison", "Unison", (1.0, 7.0), 1.0, ""),
    ParamSpec::percent("detune", "Detune", 25.0),
    ParamSpec::percent("spread", "Spread", 60.0),
    ParamSpec::choice("filter", "Filter", &["Low pass", "Band pass", "High pass"], 0),
    ParamSpec::hertz("cutoff", "Cutoff", (20.0, 20_000.0), 2400.0),
    ParamSpec::percent("resonance", "Resonance", 20.0),
    ParamSpec::linear("filter_env", "Envelope", (-100.0, 100.0), 35.0, "%"),
    ParamSpec::percent("track", "Key track", 30.0),
    ParamSpec::millis("f_attack", "F attack", 10_000.0, 2.0),
    ParamSpec::millis("f_decay", "F decay", 10_000.0, 400.0),
    ParamSpec::percent("f_sustain", "F sustain", 20.0),
    ParamSpec::millis("f_release", "F release", 10_000.0, 300.0),
    ParamSpec::millis("attack", "Attack", 10_000.0, 3.0),
    ParamSpec::millis("decay", "Decay", 10_000.0, 500.0),
    ParamSpec::percent("sustain", "Sustain", 70.0),
    ParamSpec::millis("release", "Release", 10_000.0, 200.0),
    ParamSpec::hertz("lfo_rate", "LFO rate", (0.05, 30.0), 4.0),
    ParamSpec::percent("lfo_pitch", "LFO pitch", 0.0),
    ParamSpec::percent("lfo_filter", "LFO filter", 0.0),
    ParamSpec::toggle("mono", "Mono", false),
    ParamSpec::millis("glide", "Glide", 2000.0, 0.0),
    ParamSpec::linear("volume", "Volume", (-40.0, 6.0), -9.0, "dB"),
];

const WAVE_A: usize = index(PARAMS, "wave_a");
const WAVE_B: usize = index(PARAMS, "wave_b");
const OCTAVE_B: usize = index(PARAMS, "octave_b");
const TUNE_B: usize = index(PARAMS, "tune_b");
const MIX: usize = index(PARAMS, "mix");
const WIDTH: usize = index(PARAMS, "width");
const SUB: usize = index(PARAMS, "sub");
const NOISE: usize = index(PARAMS, "noise");
const UNISON: usize = index(PARAMS, "unison");
const DETUNE: usize = index(PARAMS, "detune");
const SPREAD: usize = index(PARAMS, "spread");
const FILTER: usize = index(PARAMS, "filter");
const CUTOFF: usize = index(PARAMS, "cutoff");
const RESONANCE: usize = index(PARAMS, "resonance");
const FILTER_ENV: usize = index(PARAMS, "filter_env");
const TRACK: usize = index(PARAMS, "track");
const F_ATTACK: usize = index(PARAMS, "f_attack");
const ATTACK: usize = index(PARAMS, "attack");
const LFO_RATE: usize = index(PARAMS, "lfo_rate");
const LFO_PITCH: usize = index(PARAMS, "lfo_pitch");
const LFO_FILTER: usize = index(PARAMS, "lfo_filter");
const MONO: usize = index(PARAMS, "mono");
const GLIDE: usize = index(PARAMS, "glide");
const VOLUME: usize = index(PARAMS, "volume");
const VOICES: usize = 24 + SPARE;
const MAX_UNISON: usize = 7;
const PART: usize = 16;

#[derive(Clone, Copy, Default)]
struct Voice {
    id: u32,
    key: Glide,
    from: f32,
    phases: [[f32; 2]; MAX_UNISON],
    sub: f32,
    noise: Noise,
    amp: Envelope,
    filter: Envelope,
    filters: [Svf; 2],
    gains: (f32, f32),
    feel: Feel,
    age: u64,
}

pub struct Synth {
    rate: f32,
    waves: &'static Waves,
    params: Values<{ PARAMS.len() }>,
    voices: [Voice; VOICES],
    lfo: f32,
    age: u64,
    last_key: Option<f32>,
}

fn wave(waves: &Waves, kind: usize, phase: f32, level: usize, width: f32) -> f32 {
    match kind {
        0 => waves.saw(level, phase),
        1 => waves.pulse(level, phase, width),
        2 => waves.triangle(level, phase),
        _ => (phase * TAU).sin(),
    }
}

impl Synth {
    pub fn new(rate: f32) -> Self {
        Self {
            rate,
            waves: waves(),
            params: Values::new(PARAMS),
            voices: [Voice::default(); VOICES],
            lfo: 0.0,
            age: 0,
            last_key: None,
        }
    }

    fn set_envelopes(&self, voice: &mut Voice) {
        let p = &self.params;
        let set = |e: &mut Envelope, at: usize| {
            e.set(p.seconds(at), p.seconds(at + 1), p.part(at + 2), p.seconds(at + 3), self.rate);
        };
        set(&mut voice.amp, ATTACK);
        set(&mut voice.filter, F_ATTACK);
    }
}

impl Instrument for Synth {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.params.set(index, value) && (F_ATTACK..ATTACK + 4).contains(&index) {
            let mut voices = self.voices;
            voices.iter_mut().filter(|v| v.amp.is_on()).for_each(|v| self.set_envelopes(v));
            self.voices = voices;
        }
    }

    fn note_on(&mut self, note: NoteOn) {
        let mono = self.params.on(MONO);
        let from = self.last_key.filter(|_| self.params.get(GLIDE) > 0.0).unwrap_or(note.key);
        self.last_key = Some(note.key);
        self.age += 1;
        let (left, right) = pan_gains(note.pan);
        let gains = (left * note.velocity, right * note.velocity);
        if mono && let Some(voice) = self.voices.iter_mut().find(|v| v.amp.is_held()) {
            (voice.id, voice.key, voice.gains, voice.age) = (note.id, Glide::at(note.key), gains, self.age);
            return;
        }
        if mono {
            self.voices.iter_mut().for_each(|v| v.amp.cut());
        }
        let mut noise = Noise::default();
        let mut voice = Voice { id: note.id, key: Glide::at(note.key), from, gains, feel: note.feel, age: self.age, ..Voice::default() };
        for _ in 0..self.age % 64 {
            noise.next();
        }
        if self.params.whole(UNISON) > 1 {
            for phase in voice.phases.iter_mut().flatten() {
                *phase = wrap(noise.next());
            }
        }
        voice.noise = noise;
        voice.amp.feel(note.feel);
        voice.filter.feel(note.feel);
        self.set_envelopes(&mut voice);
        voice.amp.start();
        voice.filter.start();
        if let Some(slot) = free_voice(&mut self.voices, |v| v.amp.use_since(v.age), |v| v.amp.cut()) {
            *slot = voice;
        }
    }

    fn note_off(&mut self, id: u32) {
        for voice in self.voices.iter_mut().filter(|v| v.id == id) {
            voice.amp.release();
            voice.filter.release();
        }
    }

    fn slide(&mut self, key: f32, frames: f32) {
        let held = self.voices.iter_mut().filter(|v| v.amp.is_held()).map(|v| &mut v.key);
        if let Some(glide) = nearest_glide(held, key) {
            glide.toward(key, frames);
        }
    }

    fn reset(&mut self) {
        self.voices.iter_mut().for_each(|v| v.amp.cut());
        self.last_key = None;
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], _: &Context) {
        let p = &self.params;
        let (rate, unison) = (self.rate, p.whole(UNISON).clamp(1, MAX_UNISON));
        let (wave_a, wave_b, filter_kind) = (p.whole(WAVE_A), p.whole(WAVE_B), p.whole(FILTER));
        let (mix, sub, noise) = (p.part(MIX), p.part(SUB), p.part(NOISE));
        let width = 0.05 + p.part(WIDTH) * 0.9;
        let ratio_b = 2f32.powf(p.get(OCTAVE_B) + p.get(TUNE_B) / 12.0);
        let q = 0.6 + p.part(RESONANCE).powi(2) * 16.0;
        let volume = 10f32.powf(p.get(VOLUME) / 20.0) / (unison as f32).sqrt();
        let glide = (-(PART as f32) / (p.seconds(GLIDE).max(1e-4) * 0.3 * rate)).exp();
        let lfo_step = p.get(LFO_RATE) * PART as f32 / rate;
        let lfo_start = self.lfo;
        let place = |i: usize| if unison > 1 { i as f32 / (unison - 1) as f32 * 2.0 - 1.0 } else { 0.0 };
        let detunes: [f32; MAX_UNISON] =
            std::array::from_fn(|i| 2f32.powf(place(i) * p.part(DETUNE).powi(2) / 12.0));
        let pans: [(f32, f32); MAX_UNISON] = std::array::from_fn(|i| pan_gains(place(i) * p.part(SPREAD)));
        for voice in self.voices.iter_mut().filter(|v| v.amp.is_on()) {
            let (open, q) = (p.get(CUTOFF) * voice.feel.cutoff(), q * voice.feel.sharpness());
            let mut lfo = lfo_start;
            for (l, r) in left.chunks_mut(PART).zip(right.chunks_mut(PART)) {
                let wobble = (lfo * TAU).sin();
                lfo = wrap(lfo + lfo_step);
                let key = voice.key.advance(l.len() as f32);
                voice.from = key + (voice.from - key) * glide;
                let hertz = key_to_hertz(voice.from + wobble * p.part(LFO_PITCH).powi(2) * 12.0);
                let octaves = p.part(FILTER_ENV) * voice.filter.level() * 7.0
                    + (voice.from - 60.0) / 12.0 * p.part(TRACK)
                    + wobble * p.part(LFO_FILTER) * 3.0;
                let cutoff = open * 2f32.powf(octaves);
                voice.filters.iter_mut().for_each(|f| f.set(cutoff, q, rate));
                let step = (hertz / rate).min(0.45);
                let steps: [[f32; 2]; MAX_UNISON] = std::array::from_fn(|i| {
                    let step = (step * detunes[i]).min(0.45);
                    [step, (step * ratio_b).min(0.45)]
                });
                let levels = steps.map(|s| s.map(level_of));
                for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                    let (mut a, mut b) = (0.0, 0.0);
                    for i in 0..unison {
                        let phases = &mut voice.phases[i];
                        let x = wave(self.waves, wave_a, phases[0], levels[i][0], width) * (1.0 - mix)
                            + wave(self.waves, wave_b, phases[1], levels[i][1], width) * mix;
                        phases[0] = wrap(phases[0] + steps[i][0]);
                        phases[1] = wrap(phases[1] + steps[i][1]);
                        a += x * pans[i].0;
                        b += x * pans[i].1;
                    }
                    let extra = (voice.sub * TAU).sin() * sub + voice.noise.next() * noise * 0.5;
                    voice.sub = wrap(voice.sub + step * 0.5);
                    let pick = |(low, band, high): (f32, f32, f32)| [low, band, high][filter_kind];
                    let a = pick(voice.filters[0].next(a + extra));
                    let b = pick(voice.filters[1].next(b + extra));
                    voice.filter.next();
                    let level = voice.amp.next() * volume;
                    *l += a * level * voice.gains.0;
                    *r += b * level * voice.gains.1;
                }
            }
        }
        self.lfo = wrap(lfo_start + p.get(LFO_RATE) * left.len() as f32 / rate);
    }
}
