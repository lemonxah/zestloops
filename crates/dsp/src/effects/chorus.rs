use std::f32::consts::TAU;

use crate::common::{DelayLine, wrap};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::hertz("rate", "Rate", (0.02, 10.0), 0.6),
    ParamSpec::percent("depth", "Depth", 40.0),
    ParamSpec::linear("delay", "Delay", (0.5, 40.0), 12.0, "ms"),
    ParamSpec::linear("feedback", "Feedback", (-95.0, 95.0), 0.0, "%"),
    ParamSpec::integer("voices", "Voices", (1.0, 4.0), 2.0, ""),
    ParamSpec::percent("mix", "Mix", 45.0),
];

const RATE: usize = index(PARAMS, "rate");
const DEPTH: usize = index(PARAMS, "depth");
const DELAY: usize = index(PARAMS, "delay");
const FEEDBACK: usize = index(PARAMS, "feedback");
const VOICES: usize = index(PARAMS, "voices");
const MIX: usize = index(PARAMS, "mix");

pub struct Chorus {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    lines: [DelayLine; 2],
    phase: f32,
    last: [f32; 2],
}

impl Chorus {
    pub fn new(rate: f32) -> Self {
        let line = DelayLine::new((0.09 * rate) as usize);
        Self { rate, params: Values::new(PARAMS), lines: [line.clone(), line], phase: 0.0, last: [0.0; 2] }
    }
}

impl Effect for Chorus {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(DelayLine::reset);
        self.last = [0.0; 2];
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let p = &self.params;
        let voices = p.whole(VOICES).max(1);
        let base = p.seconds(DELAY) * self.rate;
        let depth = p.part(DEPTH) * base * 0.9;
        let (feedback, mix, step) = (p.part(FEEDBACK), p.part(MIX), p.get(RATE) / self.rate);
        for (l, r) in left.iter_mut().zip(right) {
            self.phase = wrap(self.phase + step);
            for (side, x) in [l, r].into_iter().enumerate() {
                self.lines[side].push(*x + self.last[side] * feedback);
                let mut wet = 0.0;
                for voice in 0..voices {
                    let phase = self.phase + side as f32 * 0.25 + voice as f32 / voices as f32;
                    wet += self.lines[side].read_between(base + (phase * TAU).sin() * depth);
                }
                wet /= (voices as f32).sqrt();
                self.last[side] = wet.clamp(-2.0, 2.0);
                *x = *x * (1.0 - mix * 0.5) + wet * mix;
            }
        }
    }
}
