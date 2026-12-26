use std::sync::Arc;

use crate::common::{Envelope, Glide, Noise, SPARE, db_to_gain, free_voice, nearest_glide, pan_gains};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Instrument, NoteOn, Sample, Scale};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::percent("position", "Position", 0.0),
    ParamSpec::linear("speed", "Speed", (-200.0, 200.0), 50.0, "%"),
    ParamSpec::toggle("loop", "Loop", true),
    ParamSpec::new("size", "Grain size", (5.0, 500.0), 90.0, "ms", Scale::Log),
    ParamSpec::linear("overlap", "Overlap", (1.0, 8.0), 4.0, "x"),
    ParamSpec::percent("spray", "Spray", 8.0),
    ParamSpec::integer("tune", "Tune", (-48.0, 48.0), 0.0, "st"),
    ParamSpec::linear("pitch_spray", "Pitch spray", (0.0, 12.0), 0.0, "st"),
    ParamSpec::percent("reverse", "Reverse grains", 0.0),
    ParamSpec::percent("spread", "Spread", 40.0),
    ParamSpec::toggle("track", "Key track", true),
    ParamSpec::millis("attack", "Attack", 10_000.0, 20.0),
    ParamSpec::millis("decay", "Decay", 10_000.0, 1000.0),
    ParamSpec::percent("sustain", "Sustain", 100.0),
    ParamSpec::millis("release", "Release", 10_000.0, 400.0),
    ParamSpec::linear("volume", "Volume", (-40.0, 12.0), 0.0, "dB"),
];

const POSITION: usize = index(PARAMS, "position");
const SPEED: usize = index(PARAMS, "speed");
const LOOP: usize = index(PARAMS, "loop");
const LENGTH: usize = index(PARAMS, "size");
const OVERLAP: usize = index(PARAMS, "overlap");
const SPRAY: usize = index(PARAMS, "spray");
const TUNE: usize = index(PARAMS, "tune");
const PITCH_SPRAY: usize = index(PARAMS, "pitch_spray");
const REVERSE: usize = index(PARAMS, "reverse");
const SPREAD: usize = index(PARAMS, "spread");
const TRACK: usize = index(PARAMS, "track");
const ATTACK: usize = index(PARAMS, "attack");
const VOLUME: usize = index(PARAMS, "volume");
const VOICES: usize = 12 + SPARE;
const GRAINS: usize = 10;

#[derive(Clone, Copy, Default)]
struct Grain {
    position: f64,
    step: f64,
    left: u32,
    phase: f32,
    phase_step: f32,
    gains: (f32, f32),
}

#[derive(Clone, Copy, Default)]
struct Voice {
    id: u32,
    glide: Glide,
    envelope: Envelope,
    place: f64,
    wait: f32,
    grains: [Grain; GRAINS],
    gains: (f32, f32),
    age: u64,
}

pub struct Granular {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    sample: Option<Arc<Sample>>,
    voices: [Voice; VOICES],
    noise: Noise,
    age: u64,
}

impl Granular {
    pub fn new(rate: f32, sample: Option<Arc<Sample>>) -> Self {
        let sample = sample.filter(|s| !s.is_empty());
        Self { rate, params: Values::new(PARAMS), sample, voices: [Voice::default(); VOICES], noise: Noise::default(), age: 0 }
    }

    fn set_envelope(&self, envelope: &mut Envelope) {
        let p = &self.params;
        envelope.set(p.seconds(ATTACK), p.seconds(ATTACK + 1), p.part(ATTACK + 2), p.seconds(ATTACK + 3), self.rate);
    }
}

impl Instrument for Granular {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.params.set(index, value) && (ATTACK..ATTACK + 4).contains(&index) {
            let mut voices = self.voices;
            voices.iter_mut().for_each(|v| self.set_envelope(&mut v.envelope));
            self.voices = voices;
        }
    }

    fn note_on(&mut self, note: NoteOn) {
        let Some(sample) = &self.sample else { return };
        self.age += 1;
        let (left, right) = pan_gains(note.pan);
        let mut voice = Voice {
            id: note.id,
            glide: Glide::at(note.key),
            place: self.params.part(POSITION) as f64 * sample.len() as f64,
            gains: (left * note.velocity, right * note.velocity),
            age: self.age,
            ..Voice::default()
        };
        voice.envelope.feel(note.feel);
        self.set_envelope(&mut voice.envelope);
        voice.envelope.start();
        if let Some(slot) = free_voice(&mut self.voices, |v| v.envelope.use_since(v.age), |v| v.envelope.cut()) {
            *slot = voice;
        }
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
        let Some(sample) = &self.sample else { return };
        let p = &self.params;
        let length = sample.len() as f64;
        let ratio = sample.rate as f64 / self.rate as f64;
        let forward = p.part(SPEED) as f64 * ratio;
        let size = (p.seconds(LENGTH) * self.rate).max(8.0);
        let overlap = p.get(OVERLAP);
        let level = db_to_gain(p.get(VOLUME)) / (overlap * 0.5).max(1.0).sqrt();
        for voice in self.voices.iter_mut().filter(|v| v.envelope.is_on()) {
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                voice.wait -= 1.0;
                let key = voice.glide.advance(1.0);
                if voice.wait <= 0.0 {
                    voice.wait += size / overlap;
                    let semitones = p.get(TUNE)
                        + if p.on(TRACK) { key - 60.0 } else { 0.0 }
                        + self.noise.next() * p.get(PITCH_SPRAY);
                    let back = self.noise.next() * 0.5 + 0.5 < p.part(REVERSE);
                    let step = 2f64.powf(semitones as f64 / 12.0) * ratio * if back { -1.0 } else { 1.0 };
                    let spray = (self.noise.next() * p.part(SPRAY)) as f64 * self.rate as f64 * 0.5;
                    let start = voice.place + spray + if back { size as f64 * step.abs() } else { 0.0 };
                    let pan = pan_gains(self.noise.next() * p.part(SPREAD));
                    if let Some(grain) = voice.grains.iter_mut().find(|g| g.left == 0) {
                        *grain = Grain {
                            position: start.clamp(0.0, length - 1.0),
                            step,
                            left: size as u32,
                            phase: 0.0,
                            phase_step: 1.0 / size,
                            gains: pan,
                        };
                    }
                }
                voice.place += forward;
                if voice.place >= length || voice.place < 0.0 {
                    if p.on(LOOP) {
                        voice.place = voice.place.rem_euclid(length);
                    } else {
                        voice.place = voice.place.clamp(0.0, length);
                        voice.envelope.release();
                    }
                }
                let mut out = (0.0, 0.0);
                for grain in voice.grains.iter_mut().filter(|g| g.left > 0) {
                    let x = sample.heard(grain.position, grain.step.abs(), None);
                    let window = 4.0 * grain.phase * (1.0 - grain.phase);
                    out.0 += x.0 * window * window * grain.gains.0;
                    out.1 += x.1 * window * window * grain.gains.1;
                    grain.position += grain.step;
                    grain.phase += grain.phase_step;
                    grain.left -= 1;
                    if grain.position >= length || grain.position < 0.0 {
                        grain.left = 0;
                    }
                }
                let gain = voice.envelope.next() * level;
                *l += out.0 * gain * voice.gains.0;
                *r += out.1 * gain * voice.gains.1;
            }
        }
    }
}
