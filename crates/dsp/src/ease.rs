use crate::params::{ParamSpec, Scale};
use crate::{Context, Effect, Instrument, MidiEvent, NoteOn};

const LONG: f32 = 0.01;
const DIP: f32 = 0.003;
const PART: usize = 8;
const COARSE: usize = 16;

struct Control {
    spec: &'static ParamSpec,
    now: f32,
    to: f32,
    value: f32,
    left: u32,
}

struct Moves {
    controls: Vec<Control>,
    moving: usize,
    length: f32,
    runs: bool,
}

fn is_smooth(spec: &ParamSpec) -> bool {
    matches!(spec.scale, Scale::Linear | Scale::Log | Scale::Curved)
}

impl Moves {
    fn new(params: &'static [ParamSpec], rate: f32) -> Self {
        let control = |spec: &'static ParamSpec| {
            let unit = spec.to_unit(spec.default);
            Control { spec, now: unit, to: unit, value: spec.default, left: 0 }
        };
        Self { controls: params.iter().map(control).collect(), moving: 0, length: LONG * rate, runs: false }
    }

    fn set(&mut self, index: usize, value: f32, part: usize) -> bool {
        let Some(control) = self.controls.get_mut(index) else { return true };
        let value = control.spec.clamp(value);
        if value == control.value && self.runs {
            return false;
        }
        (control.value, control.to) = (value, control.spec.to_unit(value));
        if !self.runs || !is_smooth(control.spec) {
            self.moving -= usize::from(control.left > 0);
            (control.now, control.left) = (control.to, 0);
            return true;
        }
        self.moving += usize::from(control.left == 0);
        control.left = ((self.length / part as f32) as u32).max(1);
        false
    }

    fn step(&mut self, mut put: impl FnMut(usize, f32)) {
        if self.moving == 0 {
            return;
        }
        for (index, control) in self.controls.iter_mut().enumerate().filter(|(_, c)| c.left > 0) {
            control.now += (control.to - control.now) / control.left as f32;
            control.left -= 1;
            if control.left == 0 {
                self.moving -= 1;
                put(index, control.value);
            } else {
                put(index, control.spec.from_unit(control.now));
            }
        }
    }

    fn finish(&mut self, mut put: impl FnMut(usize, f32)) {
        for (index, control) in self.controls.iter_mut().enumerate().filter(|(_, c)| c.left > 0) {
            (control.now, control.left) = (control.to, 0);
            put(index, control.value);
        }
        self.moving = 0;
    }
}

fn after(context: &Context, frames: usize, rate: f32) -> Context {
    let quarters = if context.playing { frames as f64 / rate as f64 * context.bpm as f64 / 60.0 } else { 0.0 };
    Context { quarter: context.quarter + quarters, ..*context }
}

pub struct EasedEffect {
    device: Box<dyn Effect>,
    moves: Moves,
    waiting: Vec<(usize, f32)>,
    gain: f32,
    rate: f32,
}

impl EasedEffect {
    pub fn new(device: Box<dyn Effect>, params: &'static [ParamSpec], rate: f32) -> Self {
        Self { device, moves: Moves::new(params, rate), waiting: Vec::with_capacity(params.len()), gain: 1.0, rate }
    }

    fn part(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>, context: &Context) {
        self.moves.step(|index, value| self.device.set_param(index, value));
        self.device.process(left, right, key, context);
        if self.waiting.is_empty() && self.gain >= 1.0 {
            return;
        }
        let step = 1.0 / (DIP * self.rate);
        for (l, r) in left.iter_mut().zip(right) {
            self.gain = if self.waiting.is_empty() { self.gain + step } else { self.gain - step }.clamp(0.0, 1.0);
            (*l, *r) = (*l * self.gain, *r * self.gain);
        }
        if self.gain <= 0.0 {
            self.waiting.drain(..).for_each(|(index, value)| self.device.set_param(index, value));
        }
    }
}

impl Effect for EasedEffect {
    fn set_param(&mut self, index: usize, value: f32) {
        if !self.moves.set(index, value, PART) {
            return;
        }
        if !self.moves.runs {
            self.device.set_param(index, value);
        } else if let Some(waiting) = self.waiting.iter_mut().find(|w| w.0 == index) {
            waiting.1 = value;
        } else if self.waiting.len() < self.waiting.capacity() {
            self.waiting.push((index, value));
        }
    }

    fn reset(&mut self) {
        self.moves.finish(|index, value| self.device.set_param(index, value));
        self.waiting.drain(..).for_each(|(index, value)| self.device.set_param(index, value));
        self.device.reset();
        (self.moves.runs, self.gain) = (false, 1.0);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>, context: &Context) {
        self.moves.runs = true;
        let mut at = 0;
        while at < left.len() {
            let calm = self.moves.moving == 0 && self.waiting.is_empty() && self.gain >= 1.0;
            let end = if calm { left.len() } else { (at + PART).min(left.len()) };
            let key = key.map(|(l, r)| (&l[at..end], &r[at..end]));
            self.part(&mut left[at..end], &mut right[at..end], key, &after(context, at, self.rate));
            at = end;
        }
    }

    fn latency(&self) -> usize {
        self.device.latency()
    }
}

pub struct EasedInstrument {
    device: Box<dyn Instrument>,
    moves: Moves,
    rate: f32,
}

impl EasedInstrument {
    pub fn new(device: Box<dyn Instrument>, params: &'static [ParamSpec], rate: f32) -> Self {
        Self { device, moves: Moves::new(params, rate), rate }
    }
}

impl Instrument for EasedInstrument {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.moves.set(index, value, COARSE) {
            self.device.set_param(index, value);
        }
    }

    fn note_on(&mut self, note: NoteOn) {
        self.moves.finish(|index, value| self.device.set_param(index, value));
        self.device.note_on(note);
    }

    fn note_off(&mut self, id: u32) {
        self.device.note_off(id);
    }

    fn slide(&mut self, key: f32, frames: f32) {
        self.device.slide(key, frames);
    }

    fn midi(&mut self, data: [u8; 3]) {
        self.device.midi(data);
    }

    fn take_midi(&mut self, to: &mut dyn FnMut(MidiEvent)) {
        self.device.take_midi(to);
    }

    fn reset(&mut self) {
        self.moves.finish(|index, value| self.device.set_param(index, value));
        self.device.reset();
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], context: &Context) {
        self.moves.runs = true;
        let mut at = 0;
        while at < left.len() {
            let end = if self.moves.moving == 0 { left.len() } else { (at + COARSE).min(left.len()) };
            self.moves.step(|index, value| self.device.set_param(index, value));
            self.device.render(&mut left[at..end], &mut right[at..end], &after(context, at, self.rate));
            at = end;
        }
    }
}
