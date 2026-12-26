use std::sync::Arc;

use crate::common::{Envelope, Glide, Noise, SPARE, Svf, db_to_gain, free_voice, nearest_glide, pan_gains};
use crate::params::{ParamSpec, Values, index};
use crate::sfz::{FilterKind, Looping, Patch, Zone};
use crate::{Context, Feel, Instrument, NoteOn, Sample};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::linear("volume", "Volume", (-40.0, 12.0), 0.0, "dB"),
    ParamSpec::integer("octave", "Octave", (-3.0, 3.0), 0.0, "oct"),
    ParamSpec::linear("fine", "Fine", (-100.0, 100.0), 0.0, "ct"),
    ParamSpec::percent("velocity", "Velocity", 100.0),
    ParamSpec::millis("attack", "Attack", 5000.0, 0.0),
    ParamSpec::linear("release", "Release", (0.1, 8.0), 1.0, "x"),
    ParamSpec::hertz("cutoff", "Cutoff", (20.0, 20_000.0), 20_000.0),
];

const VOLUME: usize = index(PARAMS, "volume");
const OCTAVE: usize = index(PARAMS, "octave");
const FINE: usize = index(PARAMS, "fine");
const VELOCITY: usize = index(PARAMS, "velocity");
const ATTACK: usize = index(PARAMS, "attack");
const RELEASE: usize = index(PARAMS, "release");
const CUTOFF: usize = index(PARAMS, "cutoff");
const VOICES: usize = 96 + SPARE;
const HELD: usize = 128;
const PART: usize = 16;
const OPEN: f32 = 19_500.0;

#[derive(Clone, Copy, Default)]
struct Voice {
    id: u32,
    zone: usize,
    key: Glide,
    position: f64,
    wait: u32,
    gains: (f32, f32),
    cutoff: f32,
    envelope: Envelope,
    filters: [Svf; 2],
    feel: Feel,
    held: bool,
    age: u64,
}

#[derive(Clone, Copy)]
struct Held {
    note: NoteOn,
    key: f32,
}

pub struct SfzPlayer {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    patch: Option<Arc<Patch>>,
    voices: Vec<Voice>,
    held: Vec<Held>,
    turns: Vec<u32>,
    switch: Option<u8>,
    noise: Noise,
    age: u64,
}

fn between(x: f32, range: (u8, u8), rises: bool) -> f32 {
    let (low, high) = (range.0 as f32, range.1 as f32);
    let part = if high > low { ((x - low) / (high - low)).clamp(0.0, 1.0) } else { (if rises { x >= low } else { x > low }) as u8 as f32 };
    if rises { part.sqrt() } else { (1.0 - part).sqrt() }
}

impl SfzPlayer {
    pub fn new(rate: f32, sample: Option<&Sample>) -> Self {
        let patch = sample.and_then(|s| s.font.as_ref()).and_then(|f| f.patch().cloned());
        let zones = patch.as_ref().map_or(0, |p| p.zones.len());
        Self {
            rate,
            params: Values::new(PARAMS),
            switch: patch.as_ref().and_then(|p| p.first_switch),
            patch,
            voices: vec![Voice::default(); VOICES],
            held: Vec::with_capacity(HELD),
            turns: vec![0; zones],
            noise: Noise::default(),
            age: 0,
        }
    }

    fn start(&mut self, note: NoteOn, key: f32, released: bool) {
        let Some(patch) = self.patch.clone() else { return };
        let (whole, level) = (key.round(), (note.velocity * 127.0).round().clamp(1.0, 127.0));
        if !(0.0..128.0).contains(&whole) {
            return;
        }
        let near = |range: (u8, u8), x: f32| (range.0 as f32..=range.1 as f32).contains(&x);
        if !released && patch.switches.is_some_and(|range| near(range, whole)) {
            self.switch = Some(whole as u8);
        }
        let luck = (self.noise.next() * 0.5 + 0.5).clamp(0.0, 0.999_999);
        for (index, zone) in patch.zones.iter().enumerate() {
            let fits = zone.on_release == released && near(zone.keys, whole) && near(zone.levels, level);
            if !fits || zone.switch.is_some_and(|s| self.switch != Some(s)) {
                continue;
            }
            let turn = self.turns[index];
            self.turns[index] = turn.wrapping_add(1);
            if turn % zone.turn.1 != zone.turn.0 || !(zone.chance.0..zone.chance.1).contains(&luck) {
                continue;
            }
            if zone.group != 0 {
                for voice in self.voices.iter_mut().filter(|v| v.envelope.is_on()) {
                    let other = &patch.zones[voice.zone];
                    if other.off_by == Some(zone.group) && voice.id != note.id {
                        if other.off_fast { voice.envelope.cut() } else { voice.envelope.release() }
                        voice.held = false;
                    }
                }
            }
            self.play(&patch, index, zone, note, key, level);
        }
    }

    fn play(&mut self, patch: &Patch, index: usize, zone: &Zone, note: NoteOn, key: f32, level: f32) {
        let p = &self.params;
        let Some(sound) = patch.sounds.get(zone.sound).filter(|s| !s.is_empty()) else { return };
        let track = zone.velocity * p.part(VELOCITY);
        let part = level / 127.0;
        let loud = if track >= 0.0 { 1.0 - track + track * part * part } else { 1.0 + track * part * part };
        let fades = between(key, zone.fade_keys[0], true)
            * between(key, zone.fade_keys[1], false)
            * between(level, zone.fade_levels[0], true)
            * between(level, zone.fade_levels[1], false);
        let gain = zone.gain * loud * fades;
        let (left, right) = pan_gains((zone.pan + note.pan).clamp(-1.0, 1.0));
        let mut envelope = Envelope::default();
        let release = zone.release * p.get(RELEASE);
        envelope.feel(note.feel);
        envelope.set(zone.attack + p.seconds(ATTACK), zone.decay, zone.sustain, release, self.rate);
        envelope.start();
        self.age += 1;
        let turned = zone.filter_key * (key - 60.0) + zone.filter_velocity * part;
        let voice = Voice {
            id: note.id,
            zone: index,
            key: Glide::at(key),
            position: zone.from.min(sound.len() as f64 - 1.0),
            wait: (zone.delay * self.rate) as u32,
            gains: (left * gain, right * gain),
            cutoff: zone.cutoff.map_or(f32::MAX, |c| c * 2f32.powf(turned)),
            envelope,
            filters: Default::default(),
            feel: note.feel,
            held: true,
            age: self.age,
        };
        if let Some(slot) = free_voice(&mut self.voices, |v| v.envelope.use_since(v.age), |v| v.envelope.cut()) {
            *slot = voice;
        }
    }
}

impl Instrument for SfzPlayer {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn note_on(&mut self, note: NoteOn) {
        let key = note.key + self.params.get(OCTAVE) * 12.0;
        if self.held.len() < self.held.capacity() {
            self.held.push(Held { note, key });
        }
        self.start(note, key, false);
    }

    fn note_off(&mut self, id: u32) {
        let patch = self.patch.clone();
        let zones = patch.as_ref().map_or(&[][..], |p| &p.zones);
        for voice in self.voices.iter_mut().filter(|v| v.id == id && v.envelope.is_on() && v.held) {
            let zone = &zones[voice.zone];
            voice.held = false;
            if zone.looping != Looping::ToEnd && !zone.on_release {
                voice.envelope.release();
            }
        }
        if let Some(at) = self.held.iter().position(|h| h.note.id == id) {
            let Held { note, key } = self.held.swap_remove(at);
            self.start(note, key, true);
        }
    }

    fn slide(&mut self, key: f32, frames: f32) {
        let key = key + self.params.get(OCTAVE) * 12.0;
        let held = self.voices.iter_mut().filter(|v| v.envelope.is_held() && v.held);
        if let Some(glide) = nearest_glide(held.map(|v| &mut v.key), key) {
            glide.toward(key, frames);
        }
    }

    fn reset(&mut self) {
        self.held.clear();
        self.voices.iter_mut().for_each(|v| v.envelope.cut());
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], _: &Context) {
        let Some(patch) = &self.patch else { return };
        let volume = db_to_gain(self.params.get(VOLUME));
        let fine = self.params.get(FINE) * 0.01;
        let limit = self.params.get(CUTOFF);
        for voice in self.voices.iter_mut().filter(|v| v.envelope.is_on()) {
            let zone = &patch.zones[voice.zone];
            let sound = &patch.sounds[zone.sound];
            let end = zone.to.unwrap_or(f64::MAX).min(sound.len() as f64);
            let loops = zone.loops.filter(|(a, b)| b > a && *a < end).map(|(a, b)| (a, b.min(end)));
            let loops = loops.filter(|_| match zone.looping {
                Looping::Never | Looping::ToEnd | Looping::Unset => false,
                Looping::Always => true,
                Looping::WhileHeld => voice.held,
            });
            let circle = loops.map(|(a, b)| (a as usize, b as usize));
            let cutoff = voice.cutoff.min(limit) * voice.feel.cutoff();
            let filtered = cutoff < OPEN || (zone.filter != FilterKind::Low && zone.cutoff.is_some());
            if filtered {
                let q = zone.q * voice.feel.sharpness();
                voice.filters.iter_mut().for_each(|f| f.set(cutoff.clamp(20.0, OPEN), q, self.rate));
            }
            'voice: for (l, r) in left.chunks_mut(PART).zip(right.chunks_mut(PART)) {
                let key = voice.key.advance(l.len() as f32);
                let pitch = (key - zone.root) * zone.key_track + zone.tune + fine;
                let step = (sound.rate / self.rate) as f64 * 2f64.powf(pitch as f64 / 12.0);
                for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                    if voice.wait > 0 {
                        voice.wait -= 1;
                        continue;
                    }
                    if let Some((from, to)) = loops
                        && voice.position >= to
                    {
                        voice.position = from + (voice.position - from).rem_euclid(to - from);
                    }
                    if voice.position >= end {
                        voice.envelope.stop();
                        break 'voice;
                    }
                    let (mut a, mut b) = sound.heard(voice.position, step, circle);
                    if filtered {
                        let pick = |(low, band, high): (f32, f32, f32)| match zone.filter {
                            FilterKind::Low => low,
                            FilterKind::High => high,
                            FilterKind::Band => band,
                        };
                        a = pick(voice.filters[0].next(a));
                        b = pick(voice.filters[1].next(b));
                    }
                    let level = voice.envelope.next() * volume;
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
