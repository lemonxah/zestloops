use std::f32::consts::TAU;

use crate::common::{DelayLine, wrap};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::hertz("rate", "Rate", (0.02, 8.0), 0.18),
    ParamSpec::linear("delay", "Delay", (0.0, 10.0), 1.2, "ms"),
    ParamSpec::linear("depth", "Depth", (0.0, 10.0), 2.4, "ms"),
    ParamSpec::linear("feedback", "Feedback", (-97.0, 97.0), 55.0, "%"),
    ParamSpec::linear("spread", "Stereo", (0.0, 180.0), 70.0, "deg"),
    ParamSpec::toggle("through", "Through zero", false),
    ParamSpec::percent("mix", "Mix", 50.0),
];

const RATE: usize = index(PARAMS, "rate");
const DELAY: usize = index(PARAMS, "delay");
const DEPTH: usize = index(PARAMS, "depth");
const FEEDBACK: usize = index(PARAMS, "feedback");
const SPREAD: usize = index(PARAMS, "spread");
const THROUGH: usize = index(PARAMS, "through");
const MIX: usize = index(PARAMS, "mix");
const LONGEST: f32 = 0.03;

pub struct Flanger {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    wet: [DelayLine; 2],
    dry: [DelayLine; 2],
    phase: f32,
    last: [f32; 2],
}

impl Flanger {
    pub fn new(rate: f32) -> Self {
        let line = DelayLine::new((LONGEST * rate) as usize);
        Self { rate, params: Values::new(PARAMS), wet: [line.clone(), line.clone()], dry: [line.clone(), line], phase: 0.0, last: [0.0; 2] }
    }
}

impl Effect for Flanger {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        self.wet.iter_mut().chain(&mut self.dry).for_each(DelayLine::reset);
        self.last = [0.0; 2];
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let p = &self.params;
        let (base, depth) = (p.seconds(DELAY) * self.rate, p.seconds(DEPTH) * self.rate);
        let behind = if p.on(THROUGH) { base + depth * 0.5 } else { 0.0 };
        let (feedback, mix, step) = (p.part(FEEDBACK), p.part(MIX), p.get(RATE) / self.rate);
        let spread = p.get(SPREAD) / 360.0;
        for (l, r) in left.iter_mut().zip(right) {
            self.phase = wrap(self.phase + step);
            for (side, x) in [l, r].into_iter().enumerate() {
                let turn = 0.5 - 0.5 * ((self.phase + side as f32 * spread) * TAU).cos();
                self.wet[side].push(*x + self.last[side] * feedback);
                self.dry[side].push(*x);
                let wet = self.wet[side].read_between(1.0 + base + depth * turn);
                self.last[side] = wet.clamp(-2.0, 2.0);
                let dry = self.dry[side].read_between(1.0 + behind);
                *x = dry * (1.0 - mix) + wet * mix;
            }
        }
    }
}
