use crate::common::{Coefficients, Biquad, db_to_gain, decay_factor, gain_to_db};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::linear("threshold", "Threshold", (-60.0, 0.0), -18.0, "dB"),
    ParamSpec::new("ratio", "Ratio", (1.0, 30.0), 4.0, ":1", crate::Scale::Log),
    ParamSpec::linear("knee", "Knee", (0.0, 24.0), 6.0, "dB"),
    ParamSpec::new("attack", "Attack", (0.1, 200.0), 8.0, "ms", crate::Scale::Log),
    ParamSpec::new("release", "Release", (5.0, 2000.0), 120.0, "ms", crate::Scale::Log),
    ParamSpec::linear("makeup", "Make-up", (0.0, 36.0), 0.0, "dB"),
    ParamSpec::hertz("key_cut", "Key low cut", (20.0, 1000.0), 20.0),
];

const THRESHOLD: usize = index(PARAMS, "threshold");
const RATIO: usize = index(PARAMS, "ratio");
const KNEE: usize = index(PARAMS, "knee");
const ATTACK: usize = index(PARAMS, "attack");
const RELEASE: usize = index(PARAMS, "release");
const MAKEUP: usize = index(PARAMS, "makeup");
const KEY_CUT: usize = index(PARAMS, "key_cut");

pub struct Compressor {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    reduction: f32,
    filters: [Biquad; 2],
}

impl Compressor {
    pub fn new(rate: f32) -> Self {
        let mut new = Self { rate, params: Values::new(PARAMS), reduction: 0.0, filters: Default::default() };
        new.set_filters();
        new
    }

    fn set_filters(&mut self) {
        let hertz = self.params.get(KEY_CUT);
        let c = if hertz > 21.0 { Coefficients::high_pass(hertz, 0.707, self.rate) } else { Coefficients::default() };
        self.filters.iter_mut().for_each(|f| f.coefficients = c);
    }
}

pub fn reduction_db(level: f32, threshold: f32, ratio: f32, knee: f32) -> f32 {
    let over = level - threshold;
    let slope = 1.0 - 1.0 / ratio;
    if over <= -knee / 2.0 {
        0.0
    } else if over < knee / 2.0 {
        slope * (over + knee / 2.0).powi(2) / (2.0 * knee)
    } else {
        slope * over
    }
}

impl Effect for Compressor {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.params.set(index, value) && index == KEY_CUT {
            self.set_filters();
        }
    }

    fn reset(&mut self) {
        self.reduction = 0.0;
        self.filters.iter_mut().for_each(Biquad::reset);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>, _: &Context) {
        let p = &self.params;
        let (threshold, ratio, knee) = (p.get(THRESHOLD), p.get(RATIO), p.get(KNEE));
        let attack = decay_factor(p.seconds(ATTACK), self.rate);
        let release = decay_factor(p.seconds(RELEASE), self.rate);
        let makeup = db_to_gain(p.get(MAKEUP));
        for i in 0..left.len() {
            let (a, b) = key.map_or((left[i], right[i]), |(l, r)| (l[i], r[i]));
            let level = self.filters[0].next(a).abs().max(self.filters[1].next(b).abs());
            let wanted = reduction_db(gain_to_db(level), threshold, ratio, knee);
            let keep = if wanted > self.reduction { attack } else { release };
            self.reduction = wanted + (self.reduction - wanted) * keep;
            let gain = db_to_gain(-self.reduction) * makeup;
            left[i] *= gain;
            right[i] *= gain;
        }
    }
}
