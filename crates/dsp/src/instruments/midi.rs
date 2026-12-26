use crate::params::{ParamSpec, Values, index};
use crate::{Context, Instrument, MidiEvent, NoteOn};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::integer("channel", "MIDI channel", (1.0, 16.0), 1.0, ""),
    ParamSpec::integer("program", "Program", (0.0, 128.0), 0.0, ""),
    ParamSpec::integer("midi_volume", "Volume", (0.0, 127.0), 100.0, ""),
    ParamSpec::integer("midi_pan", "Pan", (0.0, 127.0), 64.0, ""),
    ParamSpec::integer("a_number", "Controller A", (0.0, 119.0), 1.0, ""),
    ParamSpec::integer("a_value", "Value A", (0.0, 127.0), 0.0, ""),
    ParamSpec::integer("b_number", "Controller B", (0.0, 119.0), 74.0, ""),
    ParamSpec::integer("b_value", "Value B", (0.0, 127.0), 64.0, ""),
    ParamSpec::integer("c_number", "Controller C", (0.0, 119.0), 71.0, ""),
    ParamSpec::integer("c_value", "Value C", (0.0, 127.0), 64.0, ""),
    ParamSpec::integer("d_number", "Controller D", (0.0, 119.0), 91.0, ""),
    ParamSpec::integer("d_value", "Value D", (0.0, 127.0), 0.0, ""),
];

const CHANNEL: usize = index(PARAMS, "channel");
const PROGRAM: usize = index(PARAMS, "program");
const VOLUME: usize = index(PARAMS, "midi_volume");
const PAN: usize = index(PARAMS, "midi_pan");
const FIRST: usize = index(PARAMS, "a_number");
const EVENTS: usize = 512;
const NOTES: usize = 128;
const ALL_OFF: u8 = 123;

#[derive(Clone, Copy)]
struct Held {
    id: u32,
    key: u8,
    channel: u8,
}

pub struct MidiOut {
    params: Values<{ PARAMS.len() }>,
    changed: u16,
    at: u32,
    held: Vec<Held>,
    events: Vec<MidiEvent>,
}

impl Default for MidiOut {
    fn default() -> Self {
        Self { params: Values::new(PARAMS), changed: 0, at: 0, held: Vec::with_capacity(NOTES), events: Vec::with_capacity(EVENTS) }
    }
}

impl MidiOut {
    fn channel(&self) -> u8 {
        (self.params.whole(CHANNEL).clamp(1, 16) - 1) as u8
    }

    fn send(&mut self, data: [u8; 3]) {
        if self.events.len() < self.events.capacity() {
            self.events.push(MidiEvent { offset: self.at, data });
        }
    }

    fn end(&mut self, note: Held) {
        self.send([0x80 | note.channel, note.key, 0]);
    }

    fn send_changes(&mut self) {
        let changed = std::mem::take(&mut self.changed);
        let channel = self.channel();
        let is_new = |index: usize| changed & (1 << index) != 0;
        let value = |midi: &Self, index: usize| midi.params.whole(index).min(127) as u8;
        if is_new(PROGRAM) && self.params.whole(PROGRAM) > 0 {
            self.send([0xc0 | channel, self.params.whole(PROGRAM) as u8 - 1, 0]);
        }
        for (index, number) in [(VOLUME, 7), (PAN, 10)] {
            if is_new(index) {
                self.send([0xb0 | channel, number, value(self, index)]);
            }
        }
        for number in (FIRST..PARAMS.len()).step_by(2) {
            if is_new(number + 1) {
                self.send([0xb0 | channel, value(self, number), value(self, number + 1)]);
            }
        }
    }
}

impl Instrument for MidiOut {
    fn set_param(&mut self, index: usize, value: f32) {
        if index >= PARAMS.len() {
            return;
        }
        let old = self.params.get(index);
        self.params.set(index, value);
        if self.params.get(index) != old {
            self.changed |= 1 << index;
        }
    }

    fn note_on(&mut self, note: NoteOn) {
        self.send_changes();
        let (key, channel) = (note.key.round().clamp(0.0, 127.0) as u8, self.channel());
        if let Some(at) = self.held.iter().position(|h| h.key == key && h.channel == channel) {
            let old = self.held.swap_remove(at);
            self.end(old);
        }
        if self.held.len() < self.held.capacity() {
            self.held.push(Held { id: note.id, key, channel });
            self.send([0x90 | channel, key, (note.velocity * 127.0).round().clamp(1.0, 127.0) as u8]);
        }
    }

    fn note_off(&mut self, id: u32) {
        if let Some(at) = self.held.iter().position(|h| h.id == id) {
            let old = self.held.swap_remove(at);
            self.end(old);
        }
    }

    fn midi(&mut self, data: [u8; 3]) {
        self.send([data[0] & 0xf0 | self.channel(), data[1], data[2]]);
    }

    fn reset(&mut self) {
        while let Some(note) = self.held.pop() {
            self.end(note);
        }
        self.send([0xb0 | self.channel(), ALL_OFF, 0]);
    }

    fn render(&mut self, left: &mut [f32], _: &mut [f32], _: &Context) {
        self.send_changes();
        self.at += left.len() as u32;
    }

    fn take_midi(&mut self, to: &mut dyn FnMut(MidiEvent)) {
        self.events.drain(..).for_each(to);
        self.at = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_and_knobs_become_midi_messages() {
        let mut midi = MidiOut::default();
        midi.set_param(CHANNEL, 10.0);
        midi.set_param(PROGRAM, 5.0);
        midi.set_param(FIRST + 1, 90.0);
        let block = |midi: &mut MidiOut| {
            midi.render(&mut [0.0; 100], &mut [0.0; 100], &Context::default());
            midi.note_on(NoteOn { id: 7, key: 60.4, velocity: 1.0, pan: 0.0, ..Default::default() });
            midi.render(&mut [0.0; 50], &mut [0.0; 50], &Context::default());
            midi.note_off(7);
            let mut sent = Vec::new();
            midi.take_midi(&mut |e| sent.push((e.offset, e.data)));
            sent
        };
        let notes = [(100, [0x99, 60, 127]), (150, [0x89, 60, 0])];
        assert_eq!(block(&mut midi), [vec![(0, [0xc9, 4, 0]), (0, [0xb9, 1, 90])], notes.to_vec()].concat());
        assert_eq!(block(&mut midi), notes);
        midi.note_on(NoteOn { id: 8, key: 40.0, velocity: 0.0, pan: 0.0, ..Default::default() });
        midi.reset();
        let mut sent = Vec::new();
        midi.take_midi(&mut |e| sent.push(e.data));
        assert_eq!(sent, [[0x99, 40, 1], [0x89, 40, 0], [0xb9, 123, 0]]);
    }
}
