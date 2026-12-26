use std::sync::Arc;

use zeststepper_audio::{Help, Helpers, Midi, Position, Source};
use zeststepper_engine::crew::{Crew, helper_count};
use zeststepper_engine::{Engine, MidiIn};
use zeststepper_model::TICKS_PER_QUARTER;

const MIDI: usize = 1024;

struct LiveCrew(Arc<Crew>);

impl Help for LiveCrew {
    fn help(&self) {
        self.0.help(true);
    }

    fn close(&self) {
        self.0.close();
    }
}

pub struct EngineSource {
    engine: Engine,
    midi: Vec<MidiIn>,
}

impl EngineSource {
    pub fn new(engine: Engine) -> Self {
        Self { engine, midi: Vec::with_capacity(MIDI) }
    }
}

impl Source for EngineSource {
    fn render(&mut self, left: &mut [f32], right: &mut [f32], midi: &[Midi]) {
        self.midi.clear();
        self.midi.extend(midi.iter().take(MIDI).map(|m| MidiIn { offset: m.offset, data: m.data }));
        self.engine.process(left, right, &self.midi);
    }

    fn position(&self) -> Position {
        let meter = self.engine.meter();
        Position {
            playing: self.engine.is_running(),
            recording: self.engine.is_recording(),
            quarter: self.engine.tick() / TICKS_PER_QUARTER as f64,
            seconds: self.engine.seconds(),
            bpm: self.engine.bpm(),
            beats: meter.beats,
            unit: meter.unit,
        }
    }

    fn sent_midi(&self, to: &mut dyn FnMut(Midi)) {
        self.engine.sent_midi().iter().for_each(|m| to(Midi { offset: m.offset, data: m.data }));
    }

    fn set_playing(&mut self, on: bool) {
        self.engine.set_playing(on);
    }

    fn helpers(&self) -> Option<Helpers> {
        Some(Helpers { count: helper_count(), crew: Arc::new(LiveCrew(self.engine.crew().clone())) })
    }

    fn track_input(&mut self, track: u64, left: &[f32], right: &[f32], is_fed: bool) {
        if let Some(insert) = self.engine.insert(track) {
            return insert.hear(left, right, is_fed);
        }
        if let Some([to_left, to_right]) = self.engine.track_ports(track).and_then(|p| p.input.as_mut()) {
            to_left.iter_mut().zip(left).for_each(|(to, from)| *to = *from);
            to_right.iter_mut().zip(right).for_each(|(to, from)| *to = *from);
        }
    }

    fn track_output(&mut self, track: u64, left: &mut [f32], right: &mut [f32]) {
        left.fill(0.0);
        right.fill(0.0);
        if let Some(insert) = self.engine.insert(track) {
            left.iter_mut().zip(&insert.send[0]).for_each(|(to, from)| *to = *from);
            right.iter_mut().zip(&insert.send[1]).for_each(|(to, from)| *to = *from);
            return;
        }
        if let Some([from_left, from_right]) = self.engine.track_ports(track).and_then(|p| p.output.as_mut()) {
            left.iter_mut().zip(from_left.iter()).for_each(|(to, from)| *to = *from);
            right.iter_mut().zip(from_right.iter()).for_each(|(to, from)| *to = *from);
        }
    }
}
