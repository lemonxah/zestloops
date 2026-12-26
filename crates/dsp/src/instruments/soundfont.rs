use std::sync::Arc;

use rustysynth::{Synthesizer, SynthesizerSettings};

use crate::common::{Glide, db_to_gain, nearest_glide, pan_gains};
use crate::font::{Font, FontSound};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Instrument, NoteOn, Sample};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::integer("sound", "Sound", (0.0, 4095.0), 0.0, ""),
    ParamSpec::linear("volume", "Volume", (-40.0, 12.0), 0.0, "dB"),
    ParamSpec::integer("octave", "Octave", (-3.0, 3.0), 0.0, "oct"),
    ParamSpec::linear("fine", "Fine", (-100.0, 100.0), 0.0, "ct"),
    ParamSpec::percent("reverb", "Reverb", 15.0),
    ParamSpec::percent("chorus", "Chorus", 0.0),
];

const SOUND: usize = index(PARAMS, "sound");
const VOLUME: usize = index(PARAMS, "volume");
const OCTAVE: usize = index(PARAMS, "octave");
const FINE: usize = index(PARAMS, "fine");
const REVERB: usize = index(PARAMS, "reverb");
const CHORUS: usize = index(PARAMS, "chorus");
const HELD: usize = 128;
const PART: usize = 256;
const SLIDING: usize = 64;
const CHANNELS: usize = 16;
const DRUM_CHANNEL: usize = 9;
const DRUMS: i32 = 128;
const RANGE: f32 = 48.0;

#[derive(Clone, Copy)]
struct Held {
    id: u32,
    channel: usize,
    key: i32,
}

#[derive(Clone, Copy)]
struct Channel {
    pan: i32,
    bend: i32,
    first: f32,
    key: Glide,
    held: usize,
    used: u64,
}

const REST: Channel = Channel { pan: -1, bend: -1, first: 0.0, key: Glide::at(0.0), held: 0, used: 0 };

pub struct SoundFontPlayer {
    params: Values<{ PARAMS.len() }>,
    font: Option<Arc<Font>>,
    synth: Option<Synthesizer>,
    held: Vec<Held>,
    channels: [Channel; CHANNELS],
    age: u64,
    buffers: [[f32; PART]; 2],
}

impl Channel {
    fn tune(&mut self, number: usize, fine: f32, synth: &mut Synthesizer) {
        let off = self.key.now() - self.first + fine / 100.0;
        let bend = ((off / RANGE + 1.0) * 8192.0).round().clamp(0.0, 16_383.0) as i32;
        if bend != self.bend {
            self.bend = bend;
            synth.process_midi_message(number as i32, 0xe0, bend & 0x7f, bend >> 7);
        }
    }

    fn place(&mut self, number: usize, pan: f32, synth: &mut Synthesizer) {
        let pan = ((pan.clamp(-1.0, 1.0) + 1.0) * 63.5).round() as i32;
        if pan != self.pan {
            self.pan = pan;
            synth.process_midi_message(number as i32, 0xb0, 10, pan);
        }
    }
}

impl SoundFontPlayer {
    pub fn new(rate: f32, sample: Option<&Sample>) -> Self {
        let font = sample.and_then(|s| s.font.clone()).filter(|f| f.soundfont().is_some());
        let synth = font.as_ref().and_then(|font| {
            let mut settings = SynthesizerSettings::new(rate.clamp(16_000.0, 192_000.0) as i32);
            settings.block_size = 16;
            settings.maximum_polyphony = 128;
            Synthesizer::new(font.soundfont()?, &settings).ok()
        });
        let mut new =
            Self { params: Values::new(PARAMS), font, synth, held: Vec::with_capacity(HELD), channels: [REST; CHANNELS], age: 0, buffers: [[0.0; PART]; 2] };
        new.set_channels();
        new
    }

    fn sound(&self) -> Option<&FontSound> {
        let sounds = &self.font.as_ref()?.sounds;
        sounds.get(self.params.whole(SOUND).min(sounds.len() - 1))
    }

    fn set_channels(&mut self) {
        let Some((bank, program)) = self.sound().map(|s| (s.bank, s.program)) else { return };
        let Some(synth) = &mut self.synth else { return };
        let send = |index: usize| (self.params.part(index) * 127.0) as i32;
        for channel in 0..CHANNELS as i32 {
            synth.process_midi_message(channel, 0xb0, 0, if channel == DRUM_CHANNEL as i32 { bank - DRUMS } else { bank });
            synth.process_midi_message(channel, 0xc0, program, 0);
            let fixed = [(101, 0), (100, 0), (6, RANGE as i32), (7, 127), (0x5b, send(REVERB)), (0x5d, send(CHORUS))];
            for (control, value) in fixed {
                synth.process_midi_message(channel, 0xb0, control, value);
            }
        }
        self.tune();
    }

    fn tune(&mut self) {
        let fine = self.params.get(FINE);
        let Some(synth) = &mut self.synth else { return };
        for (number, channel) in self.channels.iter_mut().enumerate() {
            channel.tune(number, fine, synth);
        }
    }

    fn free_channel(&self) -> usize {
        let all = (0..CHANNELS).filter(|n| *n != DRUM_CHANNEL);
        all.min_by_key(|n| (self.channels[*n].held, self.channels[*n].used)).unwrap_or(0)
    }

    fn let_go(&mut self, at: usize) {
        let Held { channel, key, .. } = self.held.swap_remove(at);
        self.channels[channel].held = self.channels[channel].held.saturating_sub(1);
        let again = self.held.iter().any(|h| h.channel == channel && h.key == key);
        if let Some(synth) = self.synth.as_mut().filter(|_| !again) {
            synth.note_off(channel as i32, key);
        }
    }
}

impl Instrument for SoundFontPlayer {
    fn set_param(&mut self, index: usize, value: f32) {
        if !self.params.set(index, value) {
            return;
        }
        match index {
            SOUND | REVERB | CHORUS => self.set_channels(),
            FINE => self.tune(),
            _ => {}
        }
    }

    fn note_on(&mut self, note: NoteOn) {
        let drums = self.sound().is_some_and(|s| s.bank >= DRUMS);
        let wanted = note.key + if drums { 0.0 } else { self.params.get(OCTAVE) * 12.0 };
        let key = wanted.round() as i32;
        if !(0..128).contains(&key) {
            return;
        }
        if self.held.len() == self.held.capacity() {
            self.let_go(0);
        }
        let number = if drums { DRUM_CHANNEL } else { self.free_channel() };
        let fine = self.params.get(FINE);
        let Some(synth) = &mut self.synth else { return };
        self.age += 1;
        let channel = &mut self.channels[number];
        (channel.used, channel.held) = (self.age, channel.held + 1);
        if !drums {
            (channel.key, channel.first) = (Glide::at(wanted), key as f32);
            channel.tune(number, fine, synth);
        }
        channel.place(number, note.pan, synth);
        self.held.push(Held { id: note.id, channel: number, key });
        synth.note_on(number as i32, key, (note.velocity * 127.0).round().clamp(1.0, 127.0) as i32);
    }

    fn note_off(&mut self, id: u32) {
        if let Some(at) = self.held.iter().position(|h| h.id == id) {
            self.let_go(at);
        }
    }

    fn slide(&mut self, key: f32, frames: f32) {
        let key = key + self.params.get(OCTAVE) * 12.0;
        let all = self.channels.iter_mut().enumerate().filter(|(n, c)| *n != DRUM_CHANNEL && c.held > 0);
        if let Some(glide) = nearest_glide(all.map(|(_, c)| &mut c.key), key) {
            glide.toward(key, frames);
        }
    }

    fn reset(&mut self) {
        self.held.clear();
        self.channels.iter_mut().for_each(|c| c.held = 0);
        if let Some(synth) = &mut self.synth {
            synth.note_off_all(false);
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], _: &Context) {
        let gain = db_to_gain(self.params.get(VOLUME) + 6.0) * pan_gains(0.0).0;
        let fine = self.params.get(FINE);
        let Some(synth) = &mut self.synth else { return };
        let is_sliding = self.channels.iter().any(|c| c.key.is_moving());
        let part = if is_sliding { SLIDING } else { PART };
        for (left, right) in left.chunks_mut(part).zip(right.chunks_mut(part)) {
            for (number, channel) in self.channels.iter_mut().enumerate().filter(|c| c.1.key.is_moving()) {
                channel.key.advance(left.len() as f32);
                channel.tune(number, fine, synth);
            }
            let [a, b] = &mut self.buffers;
            let (a, b) = (&mut a[..left.len()], &mut b[..right.len()]);
            synth.render(a, b);
            left.iter_mut().zip(a).for_each(|(x, y)| *x += *y * gain);
            right.iter_mut().zip(b).for_each(|(x, y)| *x += *y * gain);
        }
    }
}
