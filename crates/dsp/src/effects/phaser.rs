use std::f32::consts::{PI, TAU};

use crate::common::wrap;
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::hertz("rate", "Rate", (0.02, 10.0), 0.3),
    ParamSpec::percent("depth", "Depth", 70.0),
    ParamSpec::hertz("centre", "Centre", (100.0, 6000.0), 900.0),
    ParamSpec::integer("stages", "Stages", (2.0, 12.0), 6.0, ""),
    ParamSpec::linear("feedback", "Feedback", (-95.0, 95.0), 40.0, "%"),
    ParamSpec::percent("mix", "Mix", 50.0),
];

const RATE: usize = index(PARAMS, "rate");
const DEPTH: usize = index(PARAMS, "depth");
const CENTRE: usize = index(PARAMS, "centre");
const STAGES: usize = index(PARAMS, "stages");
const FEEDBACK: usize = index(PARAMS, "feedback");
const MIX: usize = index(PARAMS, "mix");
const MAX_STAGES: usize = 12;

pub struct Phaser {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    state: [[f32; MAX_STAGES]; 2],
    last: [f32; 2],
    phase: f32,
}

impl Phaser {
    pub fn new(rate: f32) -> Self {
        Self { rate, params: Values::new(PARAMS), state: Default::default(), last: [0.0; 2], phase: 0.0 }
    }
}

impl Effect for Phaser {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        (self.state, self.last) = (Default::default(), [0.0; 2]);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let p = &self.params;
        let stages = p.whole(STAGES).clamp(2, MAX_STAGES);
        let (feedback, mix, depth) = (p.part(FEEDBACK), p.part(MIX), p.part(DEPTH) * 2.0);
        for (left, right) in left.chunks_mut(16).zip(right.chunks_mut(16)) {
            self.phase = wrap(self.phase + p.get(RATE) * left.len() as f32 / self.rate);
            for (side, block) in [left, right].into_iter().enumerate() {
                let lfo = ((self.phase + side as f32 * 0.25) * TAU).sin();
                let hertz = (p.get(CENTRE) * 2f32.powf(lfo * depth)).min(self.rate * 0.45);
                let t = (PI * hertz / self.rate).tan();
                let a = (t - 1.0) / (t + 1.0);
                for x in block {
                    let mut y = *x + self.last[side] * feedback;
                    for state in &mut self.state[side][..stages] {
                        let out = a * y + *state;
                        *state = y - a * out;
                        y = out;
                    }
                    self.last[side] = y.clamp(-4.0, 4.0);
                    *x = *x * (1.0 - mix) + y * mix;
                }
            }
        }
    }
}
