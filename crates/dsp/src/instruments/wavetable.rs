use std::f32::consts::TAU;
use std::sync::{Arc, OnceLock};

use crate::common::{Envelope, Glide, SPARE, Svf, db_to_gain, free_voice, key_to_hertz, nearest_glide, pan_gains, wrap};
use crate::fft::Fft;
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Feel, Instrument, NoteOn, Sample};

pub const TABLES: &[&str] = &["Basic", "Pulse", "Harmonics", "Vowels", "Sync", "Fold", "Bell", "Steps", "Sample"];
pub const OWN: usize = TABLES.len() - 1;
const SIZE: usize = 2048;
const FRAMES: usize = 16;
const LEVELS: usize = 10;
const VOWELS: [[f32; 3]; 5] = [[7.3, 10.9, 24.4], [5.3, 18.4, 24.8], [2.7, 22.9, 30.1], [5.7, 8.4, 24.1], [3.0, 8.7, 22.4]];

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("table", "Table", TABLES, 0),
    ParamSpec::percent("position", "Position", 30.0),
    ParamSpec::linear("env_position", "Env position", (-100.0, 100.0), 0.0, "%"),
    ParamSpec::percent("lfo_position", "LFO position", 0.0),
    ParamSpec::percent("bend", "Bend", 0.0),
    ParamSpec::integer("octave", "Octave", (-3.0, 3.0), 0.0, "oct"),
    ParamSpec::percent("sub", "Sub", 0.0),
    ParamSpec::integer("unison", "Unison", (1.0, 7.0), 1.0, ""),
    ParamSpec::percent("detune", "Detune", 25.0),
    ParamSpec::percent("spread", "Spread", 60.0),
    ParamSpec::choice("filter", "Filter", &["Off", "Low pass", "Band pass", "High pass"], 1),
    ParamSpec::hertz("cutoff", "Cutoff", (20.0, 20_000.0), 9000.0),
    ParamSpec::percent("resonance", "Resonance", 10.0),
    ParamSpec::linear("env_filter", "Env filter", (-100.0, 100.0), 0.0, "%"),
    ParamSpec::percent("lfo_filter", "LFO filter", 0.0),
    ParamSpec::millis("m_attack", "Mod attack", 10_000.0, 5.0),
    ParamSpec::millis("m_decay", "Mod decay", 10_000.0, 600.0),
    ParamSpec::percent("m_sustain", "Mod sustain", 0.0),
    ParamSpec::millis("m_release", "Mod release", 10_000.0, 300.0),
    ParamSpec::millis("attack", "Attack", 10_000.0, 3.0),
    ParamSpec::millis("decay", "Decay", 10_000.0, 600.0),
    ParamSpec::percent("sustain", "Sustain", 80.0),
    ParamSpec::millis("release", "Release", 10_000.0, 250.0),
    ParamSpec::hertz("lfo_rate", "LFO rate", (0.02, 30.0), 0.5),
    ParamSpec::percent("lfo_pitch", "LFO pitch", 0.0),
    ParamSpec::linear("volume", "Volume", (-40.0, 6.0), -8.0, "dB"),
];

const TABLE: usize = index(PARAMS, "table");
const POSITION: usize = index(PARAMS, "position");
const ENV_POSITION: usize = index(PARAMS, "env_position");
const LFO_POSITION: usize = index(PARAMS, "lfo_position");
const BEND: usize = index(PARAMS, "bend");
const OCTAVE: usize = index(PARAMS, "octave");
const SUB: usize = index(PARAMS, "sub");
const UNISON: usize = index(PARAMS, "unison");
const DETUNE: usize = index(PARAMS, "detune");
const SPREAD: usize = index(PARAMS, "spread");
const FILTER: usize = index(PARAMS, "filter");
const CUTOFF: usize = index(PARAMS, "cutoff");
const RESONANCE: usize = index(PARAMS, "resonance");
const ENV_FILTER: usize = index(PARAMS, "env_filter");
const LFO_FILTER: usize = index(PARAMS, "lfo_filter");
const M_ATTACK: usize = index(PARAMS, "m_attack");
const ATTACK: usize = index(PARAMS, "attack");
const LFO_RATE: usize = index(PARAMS, "lfo_rate");
const LFO_PITCH: usize = index(PARAMS, "lfo_pitch");
const VOLUME: usize = index(PARAMS, "volume");
const VOICES: usize = 20 + SPARE;
const MANY: usize = 7;
const PART: usize = 16;

pub struct Table {
    data: Vec<f32>,
}

fn shape(table: usize, t: f32, phase: f32) -> f32 {
    let saw = |p: f32| 1.0 - 2.0 * wrap(p);
    let mix = |a: f32, b: f32, x: f32| a + (b - a) * x;
    match table {
        0 => {
            let shapes = [(phase * TAU).sin(), 1.0 - 4.0 * (wrap(phase + 0.25) - 0.5).abs(), saw(phase), if phase < 0.5 { 1.0 } else { -1.0 }];
            let at = t * 3.0;
            let first = (at as usize).min(2);
            mix(shapes[first], shapes[first + 1], at - first as f32)
        }
        1 => {
            if phase < 0.5 - t * 0.47 { 1.0 } else { -1.0 }
        }
        2 => {
            let middle = 1.0 + t * 15.0;
            (1..=24).map(|h| ((h as f32 - middle).powi(2) / -2.5).exp() * (phase * TAU * h as f32).sin()).sum::<f32>()
                + (phase * TAU).sin() * 0.4
        }
        3 => {
            let at = t * 4.0;
            let first = (at as usize).min(3);
            let gain = |h: f32| {
                let peaks = (0..3).map(|i| {
                    let middle = mix(VOWELS[first][i], VOWELS[first + 1][i], at - first as f32);
                    ((h - middle).powi(2) / -(1.5 + i as f32)).exp() / (1.0 + i as f32 * 0.6)
                });
                peaks.sum::<f32>() + 0.05 / h
            };
            (1..=40).map(|h| gain(h as f32) * (phase * TAU * h as f32).sin()).sum()
        }
        4 => saw(phase * (1.0 + t * 5.0)) * (1.0 - phase * 0.3),
        5 => ((phase * TAU).sin() * (1.0 + t * 9.0)).sin(),
        6 => ((phase + (phase * TAU * 7.0).sin() * t * 0.35 + (phase * TAU * 3.0).sin() * t * 0.2) * TAU).sin(),
        _ => {
            let step = (phase * 32.0) as u32;
            let noise = |frame: u32| {
                let x = (step * 97 + frame * 1013 + 7).wrapping_mul(2_654_435_761);
                (x >> 16) as f32 / 32_768.0 - 1.0
            };
            let at = t * 7.0;
            mix(noise(at as u32), noise(at as u32 + 1), at.fract())
        }
    }
}

impl Table {
    fn build(fft: &Fft, frame: impl Fn(usize, usize) -> f32) -> Self {
        let mut data = vec![0.0; FRAMES * LEVELS * (SIZE + 1)];
        for (at, frames) in data.chunks_mut(LEVELS * (SIZE + 1)).enumerate() {
            let mut re: Vec<f32> = (0..SIZE).map(|i| frame(at, i)).collect();
            let mut im = vec![0.0; SIZE];
            fft.forward(&mut re, &mut im);
            (re[0], im[0]) = (0.0, 0.0);
            let energy: f32 = re.iter().zip(&im).map(|(a, b)| a * a + b * b).sum();
            let level = 0.35 * SIZE as f32 / energy.sqrt().max(1e-3);
            for (turn, out) in frames.chunks_mut(SIZE + 1).enumerate() {
                let most = (SIZE / 4) >> turn;
                let keep = |x: &[f32]| {
                    let near = |i: usize| i.min(SIZE - i) <= most.max(1);
                    x.iter().enumerate().map(|(i, v)| if near(i) { v * level } else { 0.0 }).collect::<Vec<f32>>()
                };
                let (mut a, mut b) = (keep(&re), keep(&im));
                fft.inverse(&mut a, &mut b);
                out[..SIZE].copy_from_slice(&a);
                out[SIZE] = a[0];
            }
        }
        Self { data }
    }

    fn of(sample: &Sample) -> Self {
        let whole = sample.len().max(1);
        let single = whole <= SIZE * 2;
        let place = |frame: usize, i: usize| {
            if single {
                return i as f64 / SIZE as f64 * whole as f64;
            }
            let last = whole.saturating_sub(SIZE) as f64;
            frame as f64 / (FRAMES - 1) as f64 * last + i as f64
        };
        Self::build(&Fft::new(SIZE), |frame, i| {
            let ends = if single { 1.0 } else { (i.min(SIZE - i) as f32 / 64.0).min(1.0) };
            sample.at(place(frame, i)).0 * ends
        })
    }

    fn read(&self, frame: f32, level: usize, phase: f32) -> f32 {
        let first = (frame as usize).min(FRAMES - 1);
        let next = (first + 1).min(FRAMES - 1);
        let place = phase * SIZE as f32;
        let i = (place as usize).min(SIZE - 1);
        let x = place - i as f32;
        let one = |frame: usize| {
            let at = (frame * LEVELS + level) * (SIZE + 1) + i;
            self.data[at] * (1.0 - x) + self.data[at + 1] * x
        };
        let a = one(first);
        a + (one(next) - a) * (frame - first as f32).clamp(0.0, 1.0)
    }
}

fn tables() -> &'static [Table] {
    static TABLES: OnceLock<Vec<Table>> = OnceLock::new();
    TABLES.get_or_init(|| {
        let fft = Fft::new(SIZE);
        let one = |table: usize| {
            Table::build(&fft, |frame, i| shape(table, frame as f32 / (FRAMES - 1) as f32, i as f32 / SIZE as f32))
        };
        (0..OWN).map(one).collect()
    })
}

#[derive(Clone, Copy, Default)]
struct Voice {
    id: u32,
    glide: Glide,
    phases: [f32; MANY],
    sub: f32,
    amp: Envelope,
    feel: Feel,
    moves: Envelope,
    filters: [Svf; 2],
    velocity: f32,
    pan: (f32, f32),
    age: u64,
}

pub struct Wavetable {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    tables: &'static [Table],
    own: Option<Table>,
    voices: [Voice; VOICES],
    lfo: f32,
    age: u64,
}

impl Wavetable {
    pub fn new(rate: f32, sample: Option<Arc<Sample>>) -> Self {
        let own = sample.filter(|s| !s.is_empty()).map(|s| Table::of(&s));
        let mut params = Values::new(PARAMS);
        if own.is_some() {
            params.set(TABLE, OWN as f32);
        }
        Self { rate, params, tables: tables(), own, voices: [Voice::default(); VOICES], lfo: 0.0, age: 0 }
    }

    fn set_envelopes(&self, voice: &mut Voice) {
        let p = &self.params;
        for (envelope, at) in [(&mut voice.amp, ATTACK), (&mut voice.moves, M_ATTACK)] {
            envelope.set(p.seconds(at), p.seconds(at + 1), p.part(at + 2), p.seconds(at + 3), self.rate);
        }
    }
}

impl Instrument for Wavetable {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.params.set(index, value) && (M_ATTACK..=ATTACK + 3).contains(&index) {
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
            phases: std::array::from_fn(|i| wrap(i as f32 * 0.381_966)),
            velocity: note.velocity,
            pan: pan_gains(note.pan),
            feel: note.feel,
            age: self.age,
            ..Voice::default()
        };
        voice.amp.feel(note.feel);
        voice.moves.feel(note.feel);
        self.set_envelopes(&mut voice);
        voice.amp.start();
        voice.moves.start();
        if let Some(slot) = free_voice(&mut self.voices, |v| v.amp.use_since(v.age), |v| v.amp.cut()) {
            *slot = voice;
        }
    }

    fn note_off(&mut self, id: u32) {
        for voice in self.voices.iter_mut().filter(|v| v.id == id) {
            voice.amp.release();
            voice.moves.release();
        }
    }

    fn slide(&mut self, key: f32, frames: f32) {
        let held = self.voices.iter_mut().filter(|v| v.amp.is_held()).map(|v| &mut v.glide);
        if let Some(glide) = nearest_glide(held, key) {
            glide.toward(key, frames);
        }
    }

    fn reset(&mut self) {
        self.voices.iter_mut().for_each(|v| v.amp.cut());
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], _: &Context) {
        let p = &self.params;
        let table = match (p.whole(TABLE), &self.own) {
            (OWN, Some(own)) => own,
            (OWN, None) => &self.tables[0],
            (at, _) => &self.tables[at],
        };
        let many = p.whole(UNISON).clamp(1, MANY);
        let middle = (many as f32 - 1.0) * 0.5;
        let place = |i: usize| if many > 1 { (i as f32 - middle) / middle } else { 0.0 };
        let detune = p.part(DETUNE).powi(2);
        let tunes: [f32; MANY] = std::array::from_fn(|i| 2f32.powf(place(i) * detune / 12.0));
        let sides: [(f32, f32); MANY] = std::array::from_fn(|i| pan_gains(place(i) * p.part(SPREAD)));
        let volume = db_to_gain(p.get(VOLUME)) / (many as f32).sqrt();
        let (filter, q) = (p.whole(FILTER), 0.6 + p.part(RESONANCE).powi(2) * 14.0);
        let vibrato = p.part(LFO_PITCH).powi(2) * 12.0;
        let lfo_step = p.get(LFO_RATE) * PART as f32 / self.rate;
        let (bend, sub) = (p.part(BEND) * 0.9, p.part(SUB));
        for voice in self.voices.iter_mut().filter(|v| v.amp.is_on()) {
            let (open, q) = (p.get(CUTOFF) * voice.feel.cutoff(), q * voice.feel.sharpness());
            let mut lfo = self.lfo;
            for (l, r) in left.chunks_mut(PART).zip(right.chunks_mut(PART)) {
                let wave = (lfo * TAU).sin();
                lfo = wrap(lfo + lfo_step);
                let moved = voice.moves.level();
                let key = voice.glide.advance(l.len() as f32) + p.get(OCTAVE) * 12.0 + wave * vibrato;
                let step = (key_to_hertz(key) / self.rate).min(0.45);
                let level = ((step * 1.02 * (SIZE / 2) as f32).max(1.0).log2().ceil() as usize).min(LEVELS - 1);
                let position = p.part(POSITION) + p.part(ENV_POSITION) * moved + p.part(LFO_POSITION) * wave * 0.5;
                let frame = position.clamp(0.0, 1.0) * (FRAMES - 1) as f32;
                if filter > 0 {
                    let octaves = p.part(ENV_FILTER) * moved * 8.0 + p.part(LFO_FILTER) * wave * 4.0;
                    let cutoff = (open * 2f32.powf(octaves)).clamp(20.0, 20_000.0);
                    voice.filters.iter_mut().for_each(|f| f.set(cutoff, q, self.rate));
                }
                for (l, r) in l.iter_mut().zip(r) {
                    let mut out = (0.0, 0.0);
                    for i in 0..many {
                        let phase = voice.phases[i];
                        let bent = phase + bend * (1.0 - phase) * phase;
                        let x = table.read(frame, level, bent.clamp(0.0, 1.0));
                        voice.phases[i] = wrap(phase + step * tunes[i]);
                        out.0 += x * sides[i].0;
                        out.1 += x * sides[i].1;
                    }
                    if sub > 0.0 {
                        let x = (voice.sub * TAU).sin() * sub * 0.6;
                        voice.sub = wrap(voice.sub + step * 0.5);
                        out = (out.0 + x, out.1 + x);
                    }
                    if filter > 0 {
                        let pick = |(low, band, high): (f32, f32, f32)| [low, band, high][filter - 1];
                        out = (pick(voice.filters[0].next(out.0)), pick(voice.filters[1].next(out.1)));
                    }
                    voice.moves.next();
                    let gain = voice.amp.next() * voice.velocity * volume;
                    *l += out.0 * gain * voice.pan.0;
                    *r += out.1 * gain * voice.pan.1;
                }
            }
        }
        self.lfo = wrap(self.lfo + p.get(LFO_RATE) * left.len() as f32 / self.rate);
    }
}
