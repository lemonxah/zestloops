use std::sync::Arc;

use crate::common::{Envelope, Glide, SPARE, Svf, free_voice, nearest_glide, pan_gains};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Feel, Instrument, NoteOn, Sample};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::integer("tune", "Tune", (-48.0, 48.0), 0.0, "st"),
    ParamSpec::linear("fine", "Fine", (-100.0, 100.0), 0.0, "ct"),
    ParamSpec::percent("start", "Start", 0.0),
    ParamSpec::percent("end", "End", 100.0),
    ParamSpec::toggle("hold", "Play to end", true),
    ParamSpec::toggle("loop", "Loop", false),
    ParamSpec::toggle("reverse", "Reverse", false),
    ParamSpec::toggle("cut", "Cut itself", true),
    ParamSpec::millis("attack", "Attack", 5000.0, 0.0),
    ParamSpec::millis("decay", "Decay", 10_000.0, 1000.0),
    ParamSpec::percent("sustain", "Sustain", 100.0),
    ParamSpec::millis("release", "Release", 10_000.0, 50.0),
    ParamSpec::choice("filter", "Filter", &["Off", "Low pass", "High pass", "Band pass"], 0),
    ParamSpec::hertz("cutoff", "Cutoff", (20.0, 20_000.0), 8000.0),
    ParamSpec::percent("resonance", "Resonance", 10.0),
];

const TUNE: usize = index(PARAMS, "tune");
const FINE: usize = index(PARAMS, "fine");
const START: usize = index(PARAMS, "start");
const END: usize = index(PARAMS, "end");
const HOLD: usize = index(PARAMS, "hold");
const LOOP: usize = index(PARAMS, "loop");
const REVERSE: usize = index(PARAMS, "reverse");
const CUT: usize = index(PARAMS, "cut");
const ATTACK: usize = index(PARAMS, "attack");
const DECAY: usize = index(PARAMS, "decay");
const SUSTAIN: usize = index(PARAMS, "sustain");
const RELEASE: usize = index(PARAMS, "release");
const FILTER: usize = index(PARAMS, "filter");
const CUTOFF: usize = index(PARAMS, "cutoff");
const RESONANCE: usize = index(PARAMS, "resonance");
const VOICES: usize = 32 + SPARE;
const PART: usize = 16;

#[derive(Clone, Copy, Default)]
struct Voice {
    id: u32,
    key: Glide,
    position: f64,
    gains: (f32, f32),
    envelope: Envelope,
    filters: [Svf; 2],
    feel: Feel,
    age: u64,
}

pub struct Sampler {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    sample: Option<Arc<Sample>>,
    voices: [Voice; VOICES],
    age: u64,
}

impl Sampler {
    pub fn new(rate: f32, sample: Option<Arc<Sample>>) -> Self {
        Self { rate, params: Values::new(PARAMS), sample, voices: [Voice::default(); VOICES], age: 0 }
    }

    fn range(&self, length: usize) -> (f64, f64) {
        let (a, b) = (self.params.part(START) as f64, self.params.part(END) as f64);
        let start = a.min(b) * length as f64;
        (start, (a.max(b) * length as f64).max(start + 1.0))
    }

    fn set_envelope(&self, envelope: &mut Envelope) {
        let p = &self.params;
        envelope.set(p.seconds(ATTACK), p.seconds(DECAY), p.part(SUSTAIN), p.seconds(RELEASE), self.rate);
    }
}

impl Instrument for Sampler {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.params.set(index, value) && (ATTACK..=RELEASE).contains(&index) {
            let mut voices = self.voices;
            for voice in voices.iter_mut().filter(|v| v.envelope.is_on()) {
                self.set_envelope(&mut voice.envelope);
            }
            self.voices = voices;
        }
    }

    fn note_on(&mut self, note: NoteOn) {
        let Some(sample) = self.sample.clone().filter(|s| !s.is_empty()) else { return };
        if self.params.on(CUT) {
            self.voices.iter_mut().for_each(|v| v.envelope.cut());
        }
        let (start, end) = self.range(sample.len());
        let mut envelope = Envelope::default();
        envelope.feel(note.feel);
        self.set_envelope(&mut envelope);
        envelope.start();
        let (left, right) = pan_gains(note.pan);
        self.age += 1;
        let voice = Voice {
            id: note.id,
            key: Glide::at(note.key),
            position: if self.params.on(REVERSE) { end - 1.0 } else { start },
            gains: (left * note.velocity, right * note.velocity),
            envelope,
            filters: Default::default(),
            feel: note.feel,
            age: self.age,
        };
        if let Some(slot) = free_voice(&mut self.voices, |v| v.envelope.use_since(v.age), |v| v.envelope.cut()) {
            *slot = voice;
        }
    }

    fn note_off(&mut self, id: u32) {
        if self.params.on(HOLD) && !self.params.on(LOOP) {
            return;
        }
        for voice in self.voices.iter_mut().filter(|v| v.id == id) {
            voice.envelope.release();
        }
    }

    fn slide(&mut self, key: f32, frames: f32) {
        let held = self.voices.iter_mut().filter(|v| v.envelope.is_held()).map(|v| &mut v.key);
        if let Some(glide) = nearest_glide(held, key) {
            glide.toward(key, frames);
        }
    }

    fn reset(&mut self) {
        self.voices.iter_mut().for_each(|v| v.envelope.cut());
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], _: &Context) {
        let Some(sample) = &self.sample else { return };
        let (start, end) = self.range(sample.len());
        let reverse = self.params.on(REVERSE);
        let looped = self.params.on(LOOP);
        let circle = looped.then_some((start as usize, end as usize));
        let filter = self.params.whole(FILTER);
        let q = 0.6 + self.params.part(RESONANCE).powi(2) * 14.0;
        let tune = self.params.get(TUNE) + self.params.get(FINE) * 0.01 - 60.0;
        for voice in self.voices.iter_mut().filter(|v| v.envelope.is_on()) {
            if filter > 0 {
                let (cutoff, q) = (self.params.get(CUTOFF) * voice.feel.cutoff(), q * voice.feel.sharpness());
                voice.filters.iter_mut().for_each(|f| f.set(cutoff, q, self.rate));
            }
            'voice: for (l, r) in left.chunks_mut(PART).zip(right.chunks_mut(PART)) {
                let key = voice.key.advance(l.len() as f32);
                let step = (sample.rate / self.rate) as f64 * 2f64.powf((key + tune) as f64 / 12.0);
                let step = if reverse { -step } else { step };
                for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                    if voice.position >= end || voice.position < start {
                        if !looped {
                            voice.envelope.stop();
                            break 'voice;
                        }
                        voice.position = start + (voice.position - start).rem_euclid(end - start);
                    }
                    let (mut a, mut b) = sample.heard(voice.position, step.abs(), circle);
                    if filter > 0 {
                        let pick = |(low, band, high): (f32, f32, f32)| [low, high, band][filter - 1];
                        a = pick(voice.filters[0].next(a));
                        b = pick(voice.filters[1].next(b));
                    }
                    let level = voice.envelope.next();
                    *l += a * level * voice.gains.0;
                    *r += b * level * voice.gains.1;
                    voice.position += step;
                    if !voice.envelope.is_on() {
                        break 'voice;
                    }
                }
            }
        }
    }
}
