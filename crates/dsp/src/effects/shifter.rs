use std::f32::consts::TAU;

use crate::common::wrap;
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

const REAL: [f32; 4] = [0.479_400_86, 0.876_218_5, 0.976_597_5, 0.997_499_3];
const TURNED: [f32; 4] = [0.161_758_5, 0.733_028_9, 0.945_349_7, 0.990_599_16];

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("mode", "Mode", &["Shift", "Ring"], 0),
    ParamSpec::linear("shift", "Shift", (-2000.0, 2000.0), 60.0, "Hz"),
    ParamSpec::linear("fine", "Fine", (-10.0, 10.0), 0.0, "Hz"),
    ParamSpec::toggle("opposite", "Opposite sides", false),
    ParamSpec::percent("feedback", "Feedback", 0.0),
    ParamSpec::percent("mix", "Mix", 50.0),
];

const MODE: usize = index(PARAMS, "mode");
const SHIFT: usize = index(PARAMS, "shift");
const FINE: usize = index(PARAMS, "fine");
const OPPOSITE: usize = index(PARAMS, "opposite");
const FEEDBACK: usize = index(PARAMS, "feedback");
const MIX: usize = index(PARAMS, "mix");

#[derive(Clone, Copy, Default)]
struct Pass {
    x: [f32; 2],
    y: [f32; 2],
}

impl Pass {
    fn next(&mut self, x: f32, a: f32) -> f32 {
        let y = a * (x + self.y[1]) - self.x[1];
        (self.x, self.y) = ([x, self.x[0]], [y, self.y[0]]);
        y
    }
}

#[derive(Clone, Copy, Default)]
struct Side {
    passes: [[Pass; 4]; 2],
    late: f32,
    last: f32,
}

impl Side {
    fn next(&mut self, x: f32) -> (f32, f32) {
        let [a, b] = &mut self.passes;
        let re = a.iter_mut().zip(REAL).fold(x, |x, (pass, k)| pass.next(x, k));
        let im = b.iter_mut().zip(TURNED).fold(x, |x, (pass, k)| pass.next(x, k));
        (std::mem::replace(&mut self.late, re), im)
    }
}

pub struct Shifter {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    sides: [Side; 2],
    phase: f32,
}

impl Shifter {
    pub fn new(rate: f32) -> Self {
        Self { rate, params: Values::new(PARAMS), sides: [Side::default(); 2], phase: 0.0 }
    }
}

impl Effect for Shifter {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        self.sides = [Side::default(); 2];
        self.phase = 0.0;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let p = &self.params;
        let step = (p.get(SHIFT) + p.get(FINE)) / self.rate;
        let (feedback, mix, ring) = (p.part(FEEDBACK) * 0.9, p.part(MIX), p.whole(MODE) == 1);
        let turns = [1.0, if p.on(OPPOSITE) { -1.0 } else { 1.0 }];
        for (l, r) in left.iter_mut().zip(right) {
            self.phase = wrap(self.phase + step);
            let (sin, cos) = (self.phase * TAU).sin_cos();
            for ((side, x), turn) in self.sides.iter_mut().zip([l, r]).zip(turns) {
                let input = *x + side.last * feedback;
                let (re, im) = side.next(input);
                let wet = if ring { re * cos } else { re * cos + im * sin * turn };
                side.last = wet.clamp(-2.0, 2.0);
                *x += (wet - *x) * mix;
            }
        }
    }
}
