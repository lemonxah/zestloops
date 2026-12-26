use crate::common::{Biquad, Coefficients, Smooth, db_to_gain, pan_gains};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const STEREO_PARAMS: &[ParamSpec] = &[
    ParamSpec::linear("width", "Width", (0.0, 200.0), 100.0, "%"),
    ParamSpec::hertz("mono_below", "Mono below", (20.0, 500.0), 20.0),
];

const WIDTH: usize = index(STEREO_PARAMS, "width");
const MONO_BELOW: usize = index(STEREO_PARAMS, "mono_below");

pub struct Stereo {
    rate: f32,
    params: Values<{ STEREO_PARAMS.len() }>,
    width: Smooth,
    cut: Biquad,
}

impl Stereo {
    pub fn new(rate: f32) -> Self {
        Self { rate, params: Values::new(STEREO_PARAMS), width: Smooth::new(1.0, rate), cut: Biquad::default() }
    }
}

impl Effect for Stereo {
    fn set_param(&mut self, index: usize, value: f32) {
        if !self.params.set(index, value) {
            return;
        }
        self.width.set(self.params.part(WIDTH));
        let hertz = self.params.get(MONO_BELOW);
        self.cut.coefficients =
            if hertz > 21.0 { Coefficients::high_pass(hertz, 0.707, self.rate) } else { Coefficients::default() };
    }

    fn reset(&mut self) {
        self.width.snap();
        self.cut.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        for (l, r) in left.iter_mut().zip(right) {
            let middle = (*l + *r) * 0.5;
            let side = self.cut.next((*l - *r) * 0.5) * self.width.next();
            (*l, *r) = (middle + side, middle - side);
        }
    }
}

pub const GAIN_PARAMS: &[ParamSpec] = &[
    ParamSpec::linear("gain", "Gain", (-60.0, 24.0), 0.0, "dB"),
    ParamSpec::linear("balance", "Balance", (-100.0, 100.0), 0.0, "%"),
    ParamSpec::toggle("mono", "Mono", false),
    ParamSpec::toggle("flip_left", "Flip left", false),
    ParamSpec::toggle("flip_right", "Flip right", false),
];

const GAIN: usize = index(GAIN_PARAMS, "gain");
const BALANCE: usize = index(GAIN_PARAMS, "balance");
const MONO: usize = index(GAIN_PARAMS, "mono");
const FLIP_LEFT: usize = index(GAIN_PARAMS, "flip_left");
const FLIP_RIGHT: usize = index(GAIN_PARAMS, "flip_right");

pub struct Gain {
    params: Values<{ GAIN_PARAMS.len() }>,
    gains: [Smooth; 2],
}

impl Gain {
    pub fn new(rate: f32) -> Self {
        Self { params: Values::new(GAIN_PARAMS), gains: [Smooth::new(1.0, rate); 2] }
    }
}

impl Effect for Gain {
    fn set_param(&mut self, index: usize, value: f32) {
        if !self.params.set(index, value) {
            return;
        }
        let db = self.params.get(GAIN);
        let gain = if db <= -60.0 { 0.0 } else { db_to_gain(db) };
        let (left, right) = pan_gains(self.params.part(BALANCE));
        let sign = |on: usize| if self.params.on(on) { -1.0 } else { 1.0 };
        self.gains[0].set(gain * left * sign(FLIP_LEFT));
        self.gains[1].set(gain * right * sign(FLIP_RIGHT));
    }

    fn reset(&mut self) {
        self.gains.iter_mut().for_each(Smooth::snap);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let mono = self.params.on(MONO);
        for (l, r) in left.iter_mut().zip(right) {
            if mono {
                let middle = (*l + *r) * 0.5;
                (*l, *r) = (middle, middle);
            }
            *l *= self.gains[0].next();
            *r *= self.gains[1].next();
        }
    }
}
