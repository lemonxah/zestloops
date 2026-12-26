use std::f32::consts::TAU;

use crate::common::{Envelope, Glide, SPARE, Use, db_to_gain, free_voice, key_to_hertz, nearest_glide, pan_gains, wrap};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Instrument, NoteOn, Scale};

const WAYS: &[&str] = &[
    "D > C > B > A",
    "C + D > B > A",
    "D > C > A, B > A",
    "D > C, B > A",
    "D > A + B + C",
    "D > C, A, B",
    "D > B > A, C > A",
    "A, B, C, D",
];
const FEEDS: [[u8; 4]; 8] = [
    [0b0010, 0b0100, 0b1000, 0],
    [0b0010, 0b1100, 0, 0],
    [0b0110, 0, 0b1000, 0],
    [0b0010, 0, 0b1000, 0],
    [0b1000, 0b1000, 0b1000, 0],
    [0, 0, 0b1000, 0],
    [0b0110, 0b1000, 0, 0],
    [0, 0, 0, 0],
];
const HEARD: [u8; 8] = [0b0001, 0b0001, 0b0001, 0b0101, 0b0111, 0b0111, 0b0001, 0b1111];

const fn ratio(id: &'static str, name: &'static str, value: f32) -> ParamSpec {
    ParamSpec::new(id, name, (0.25, 24.0), value, "x", Scale::Log)
}

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("way", "Connections", WAYS, 3),
    ParamSpec::percent("feedback", "D feedback", 0.0),
    ParamSpec::percent("touch", "Velocity to tone", 40.0),
    ParamSpec::hertz("lfo_rate", "LFO rate", (0.05, 30.0), 5.0),
    ParamSpec::percent("lfo_pitch", "LFO pitch", 0.0),
    ParamSpec::linear("volume", "Volume", (-40.0, 6.0), -9.0, "dB"),
    ratio("a_ratio", "A ratio", 1.0),
    ParamSpec::percent("a_level", "A level", 100.0),
    ParamSpec::millis("a_attack", "A attack", 10_000.0, 2.0),
    ParamSpec::millis("a_decay", "A decay", 20_000.0, 1800.0),
    ParamSpec::percent("a_sustain", "A sustain", 30.0),
    ParamSpec::millis("a_release", "A release", 10_000.0, 250.0),
    ratio("b_ratio", "B ratio", 14.0),
    ParamSpec::percent("b_level", "B level", 30.0),
    ParamSpec::millis("b_attack", "B attack", 10_000.0, 1.0),
    ParamSpec::millis("b_decay", "B decay", 20_000.0, 400.0),
    ParamSpec::percent("b_sustain", "B sustain", 0.0),
    ParamSpec::millis("b_release", "B release", 10_000.0, 200.0),
    ratio("c_ratio", "C ratio", 1.0),
    ParamSpec::percent("c_level", "C level", 80.0),
    ParamSpec::millis("c_attack", "C attack", 10_000.0, 2.0),
    ParamSpec::millis("c_decay", "C decay", 20_000.0, 2200.0),
    ParamSpec::percent("c_sustain", "C sustain", 20.0),
    ParamSpec::millis("c_release", "C release", 10_000.0, 250.0),
    ratio("d_ratio", "D ratio", 1.0),
    ParamSpec::percent("d_level", "D level", 35.0),
    ParamSpec::millis("d_attack", "D attack", 10_000.0, 1.0),
    ParamSpec::millis("d_decay", "D decay", 20_000.0, 1500.0),
    ParamSpec::percent("d_sustain", "D sustain", 20.0),
    ParamSpec::millis("d_release", "D release", 10_000.0, 250.0),
];

const WAY: usize = index(PARAMS, "way");
const FEEDBACK: usize = index(PARAMS, "feedback");
const TOUCH: usize = index(PARAMS, "touch");
const LFO_RATE: usize = index(PARAMS, "lfo_rate");
const LFO_PITCH: usize = index(PARAMS, "lfo_pitch");
const VOLUME: usize = index(PARAMS, "volume");
const FIRST: usize = index(PARAMS, "a_ratio");
const EACH: usize = index(PARAMS, "b_ratio") - FIRST;
const VOICES: usize = 24 + SPARE;
const PART: usize = 16;
const DEPTH: f32 = 2.2;

#[derive(Clone, Copy, Default)]
struct Voice {
    id: u32,
    glide: Glide,
    phases: [f32; 4],
    last: [f32; 2],
    envelopes: [Envelope; 4],
    velocity: f32,
    pan: (f32, f32),
    cut: bool,
    age: u64,
}

pub struct Fm {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    voices: [Voice; VOICES],
    lfo: f32,
    age: u64,
}

impl Fm {
    pub fn new(rate: f32) -> Self {
        Self { rate, params: Values::new(PARAMS), voices: [Voice::default(); VOICES], lfo: 0.0, age: 0 }
    }

    fn set_envelopes(&self, voice: &mut Voice) {
        for (i, envelope) in voice.envelopes.iter_mut().enumerate() {
            let (at, p) = (FIRST + i * EACH + 2, &self.params);
            envelope.set(p.seconds(at), p.seconds(at + 1), p.part(at + 2), p.seconds(at + 3), self.rate);
        }
    }

    fn heard(&self) -> u8 {
        HEARD[self.params.whole(WAY)]
    }
}

impl Voice {
    fn is_on(&self, heard: u8) -> bool {
        self.envelopes.iter().enumerate().any(|(i, e)| heard & (1 << i) != 0 && e.is_on())
    }

    fn is_held(&self) -> bool {
        self.envelopes.iter().any(Envelope::is_held)
    }
}

impl Instrument for Fm {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.params.set(index, value) && index >= FIRST && (index - FIRST) % EACH >= 2 {
            let mut voices = self.voices;
            voices.iter_mut().for_each(|v| self.set_envelopes(v));
            self.voices = voices;
        }
    }

    fn note_on(&mut self, note: NoteOn) {
        self.age += 1;
        let mut voice = Voice {
            id: note.id,
            glide: Glide::at(note.key),
            velocity: note.velocity,
            pan: pan_gains(note.pan),
            age: self.age,
            ..Voice::default()
        };
        voice.envelopes.iter_mut().for_each(|e| e.feel(note.feel));
        self.set_envelopes(&mut voice);
        voice.envelopes.iter_mut().for_each(Envelope::start);
        let heard = self.heard();
        let state = |v: &Voice| Use { on: v.is_on(heard), full: !v.cut, held: v.is_held(), age: v.age };
        let cut = |v: &mut Voice| {
            v.cut = true;
            v.envelopes.iter_mut().for_each(Envelope::cut);
        };
        if let Some(slot) = free_voice(&mut self.voices, state, cut) {
            *slot = voice;
        }
    }

    fn note_off(&mut self, id: u32) {
        for voice in self.voices.iter_mut().filter(|v| v.id == id) {
            voice.envelopes.iter_mut().for_each(Envelope::release);
        }
    }

    fn slide(&mut self, key: f32, frames: f32) {
        let held = self.voices.iter_mut().filter(|v| v.is_held()).map(|v| &mut v.glide);
        if let Some(glide) = nearest_glide(held, key) {
            glide.toward(key, frames);
        }
    }

    fn reset(&mut self) {
        self.voices.iter_mut().flat_map(|v| &mut v.envelopes).for_each(Envelope::cut);
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], _: &Context) {
        let p = &self.params;
        let way = p.whole(WAY);
        let (feeds, heard) = (FEEDS[way], HEARD[way]);
        let feedback = p.part(FEEDBACK).powi(2) * 0.6;
        let touch = p.part(TOUCH);
        let volume = db_to_gain(p.get(VOLUME)) / (heard.count_ones() as f32).sqrt();
        let ratios: [f32; 4] = std::array::from_fn(|i| p.get(FIRST + i * EACH));
        let levels: [f32; 4] = std::array::from_fn(|i| {
            let level = p.part(FIRST + i * EACH + 1);
            if heard & (1 << i) != 0 { level * level } else { level * level * DEPTH }
        });
        let lfo_step = p.get(LFO_RATE) * PART as f32 / self.rate;
        let vibrato = p.part(LFO_PITCH).powi(2) * 12.0;
        for voice in self.voices.iter_mut().filter(|v| v.is_on(heard)) {
            let mut lfo = self.lfo;
            let bright = 1.0 - touch + touch * voice.velocity;
            for (l, r) in left.chunks_mut(PART).zip(right.chunks_mut(PART)) {
                let key = voice.glide.advance(l.len() as f32) + (lfo * TAU).sin() * vibrato;
                lfo = wrap(lfo + lfo_step);
                let base = key_to_hertz(key) / self.rate;
                let steps = ratios.map(|ratio| base * ratio);
                let quiet = steps.map(|step| ((0.5 - step) * 20.0).clamp(0.0, 1.0));
                for (l, r) in l.iter_mut().zip(r) {
                    let mut out = [0.0f32; 4];
                    let mut sum = 0.0;
                    for i in (0..4).rev() {
                        let mut bend = if i == 3 { (voice.last[0] + voice.last[1]) * 0.5 * feedback } else { 0.0 };
                        for (from, x) in out.iter().enumerate().skip(i + 1) {
                            if feeds[i] & (1 << from) != 0 {
                                bend += x;
                            }
                        }
                        let wave = ((voice.phases[i] + bend) * TAU).sin();
                        voice.phases[i] = wrap(voice.phases[i] + steps[i].min(0.5));
                        if i == 3 {
                            voice.last = [voice.last[1], wave];
                        }
                        out[i] = wave * voice.envelopes[i].next() * levels[i] * quiet[i];
                        if heard & (1 << i) != 0 {
                            sum += out[i];
                        } else {
                            out[i] *= bright;
                        }
                    }
                    let level = sum * volume * voice.velocity;
                    *l += level * voice.pan.0;
                    *r += level * voice.pan.1;
                }
            }
        }
        self.lfo = wrap(self.lfo + p.get(LFO_RATE) * left.len() as f32 / self.rate);
    }
}
