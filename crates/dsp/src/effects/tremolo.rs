use std::f32::consts::TAU;

use crate::common::{Smooth, wrap};
use crate::effects::delay::{QUARTERS, TIMES};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("sync", "Time", TIMES, 6),
    ParamSpec::hertz("rate", "Free rate", (0.05, 40.0), 4.0),
    ParamSpec::percent("depth", "Depth", 60.0),
    ParamSpec::percent("shape", "Square", 0.0),
    ParamSpec::linear("offset", "Left / right", (0.0, 180.0), 0.0, "deg"),
];

const SYNC: usize = index(PARAMS, "sync");
const RATE: usize = index(PARAMS, "rate");
const DEPTH: usize = index(PARAMS, "depth");
const SHAPE: usize = index(PARAMS, "shape");
const OFFSET: usize = index(PARAMS, "offset");

pub struct Tremolo {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    phase: f32,
    gains: [Smooth; 2],
}

impl Tremolo {
    pub fn new(rate: f32) -> Self {
        let gain = Smooth::new(1.0, rate / 4.0);
        Self { rate, params: Values::new(PARAMS), phase: 0.0, gains: [gain; 2] }
    }
}

impl Effect for Tremolo {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        self.phase = 0.0;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, context: &Context) {
        let p = &self.params;
        let quarters = QUARTERS[p.whole(SYNC)];
        let step = if quarters > 0.0 { context.bpm / 60.0 / quarters / self.rate } else { p.get(RATE) / self.rate };
        if quarters > 0.0 && context.playing {
            self.phase = (context.quarter / quarters as f64).fract() as f32;
        }
        let (depth, hard, offset) = (p.part(DEPTH), 1.0 + p.part(SHAPE).powi(2) * 40.0, p.get(OFFSET) / 360.0);
        for (l, r) in left.iter_mut().zip(right) {
            for (side, x) in [l, r].into_iter().enumerate() {
                let wave = (((self.phase + side as f32 * offset) * TAU).cos() * hard).clamp(-1.0, 1.0);
                self.gains[side].set(1.0 - depth * (0.5 - 0.5 * wave));
                *x *= self.gains[side].next();
            }
            self.phase = wrap(self.phase + step);
        }
    }
}
