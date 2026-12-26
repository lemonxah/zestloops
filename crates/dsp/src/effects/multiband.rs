use crate::common::{Biquad, Coefficients, db_to_gain, decay_factor, gain_to_db};
use crate::effects::compressor::reduction_db;
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect, Scale};

const fn ratio(id: &'static str, name: &'static str) -> ParamSpec {
    ParamSpec::new(id, name, (1.0, 30.0), 3.0, ":1", Scale::Log)
}

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::hertz("low_split", "Low / mid", (40.0, 1000.0), 160.0),
    ParamSpec::hertz("high_split", "Mid / high", (1000.0, 12_000.0), 2800.0),
    ParamSpec::new("attack", "Attack", (0.1, 200.0), 12.0, "ms", Scale::Log),
    ParamSpec::new("release", "Release", (5.0, 2000.0), 140.0, "ms", Scale::Log),
    ParamSpec::percent("mix", "Mix", 100.0),
    ParamSpec::linear("low_threshold", "Low threshold", (-60.0, 0.0), -20.0, "dB"),
    ratio("low_ratio", "Low ratio"),
    ParamSpec::linear("low_gain", "Low gain", (-24.0, 24.0), 0.0, "dB"),
    ParamSpec::linear("mid_threshold", "Mid threshold", (-60.0, 0.0), -20.0, "dB"),
    ratio("mid_ratio", "Mid ratio"),
    ParamSpec::linear("mid_gain", "Mid gain", (-24.0, 24.0), 0.0, "dB"),
    ParamSpec::linear("high_threshold", "High threshold", (-60.0, 0.0), -24.0, "dB"),
    ratio("high_ratio", "High ratio"),
    ParamSpec::linear("high_gain", "High gain", (-24.0, 24.0), 0.0, "dB"),
];

const LOW_SPLIT: usize = index(PARAMS, "low_split");
const HIGH_SPLIT: usize = index(PARAMS, "high_split");
const ATTACK: usize = index(PARAMS, "attack");
const RELEASE: usize = index(PARAMS, "release");
const MIX: usize = index(PARAMS, "mix");
const BANDS: usize = index(PARAMS, "low_threshold");
const Q: f32 = std::f32::consts::FRAC_1_SQRT_2;

#[derive(Clone, Copy, Default)]
struct Split {
    low: [Biquad; 2],
    high: [Biquad; 2],
}

impl Split {
    fn set(&mut self, hertz: f32, rate: f32) {
        self.low.iter_mut().for_each(|f| f.coefficients = Coefficients::low_pass(hertz, Q, rate));
        self.high.iter_mut().for_each(|f| f.coefficients = Coefficients::high_pass(hertz, Q, rate));
    }

    fn next(&mut self, x: f32) -> (f32, f32) {
        let low = self.low.iter_mut().fold(x, |x, f| f.next(x));
        (low, self.high.iter_mut().fold(x, |x, f| f.next(x)))
    }

    fn reset(&mut self) {
        self.low.iter_mut().chain(&mut self.high).for_each(Biquad::reset);
    }
}

#[derive(Clone, Copy, Default)]
struct Side {
    first: Split,
    second: Split,
    even: Split,
}

impl Side {
    fn next(&mut self, x: f32) -> [f32; 3] {
        let (low, rest) = self.first.next(x);
        let (mid, high) = self.second.next(rest);
        let (a, b) = self.even.next(low);
        [a + b, mid, high]
    }
}

pub struct Multiband {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    sides: [Side; 2],
    reductions: [f32; 3],
}

impl Multiband {
    pub fn new(rate: f32) -> Self {
        let mut new = Self { rate, params: Values::new(PARAMS), sides: Default::default(), reductions: [0.0; 3] };
        new.set_splits();
        new
    }

    fn set_splits(&mut self) {
        let (low, high) = (self.params.get(LOW_SPLIT), self.params.get(HIGH_SPLIT));
        for side in &mut self.sides {
            side.first.set(low, self.rate);
            side.second.set(high, self.rate);
            side.even.set(high, self.rate);
        }
    }
}

impl Effect for Multiband {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.params.set(index, value) && index <= HIGH_SPLIT {
            self.set_splits();
        }
    }

    fn reset(&mut self) {
        self.reductions = [0.0; 3];
        self.sides.iter_mut().flat_map(|s| [&mut s.first, &mut s.second, &mut s.even]).for_each(Split::reset);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let p = &self.params;
        let attack = decay_factor(p.seconds(ATTACK), self.rate);
        let release = decay_factor(p.seconds(RELEASE), self.rate);
        let mix = p.part(MIX);
        let band = |i: usize| (p.get(BANDS + i * 3), p.get(BANDS + i * 3 + 1), db_to_gain(p.get(BANDS + i * 3 + 2)));
        let bands: [(f32, f32, f32); 3] = std::array::from_fn(band);
        for (l, r) in left.iter_mut().zip(right) {
            let [a, b] = &mut self.sides;
            let (a, b) = (a.next(*l), b.next(*r));
            let mut out = [0.0; 2];
            for (i, (threshold, ratio, gain)) in bands.into_iter().enumerate() {
                let wanted = reduction_db(gain_to_db(a[i].abs().max(b[i].abs())), threshold, ratio, 6.0);
                let last = &mut self.reductions[i];
                *last = wanted + (*last - wanted) * if wanted > *last { attack } else { release };
                let gain = 1.0 - mix + mix * db_to_gain(-*last) * gain;
                out[0] += a[i] * gain;
                out[1] += b[i] * gain;
            }
            (*l, *r) = (out[0], out[1]);
        }
    }
}
