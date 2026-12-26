use crate::common::{Biquad, Coefficients, gain_to_db};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

const GAIN: (f32, f32) = (-18.0, 18.0);
const RANGE: (f32, f32) = (20.0, 20_000.0);
const Q: (f32, f32) = (0.2, 12.0);

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::toggle("low_cut", "Low cut", false),
    ParamSpec::hertz("low_cut_hz", "Cut below", RANGE, 30.0),
    ParamSpec::linear("low_gain", "Low", GAIN, 0.0, "dB"),
    ParamSpec::hertz("low_hz", "Low at", RANGE, 110.0),
    ParamSpec::linear("mid_a_gain", "Mid A", GAIN, 0.0, "dB"),
    ParamSpec::hertz("mid_a_hz", "Mid A at", RANGE, 500.0),
    ParamSpec::new("mid_a_q", "Mid A width", Q, 1.0, "", crate::Scale::Log),
    ParamSpec::linear("mid_b_gain", "Mid B", GAIN, 0.0, "dB"),
    ParamSpec::hertz("mid_b_hz", "Mid B at", RANGE, 2500.0),
    ParamSpec::new("mid_b_q", "Mid B width", Q, 1.0, "", crate::Scale::Log),
    ParamSpec::linear("high_gain", "High", GAIN, 0.0, "dB"),
    ParamSpec::hertz("high_hz", "High at", RANGE, 8000.0),
    ParamSpec::toggle("high_cut", "High cut", false),
    ParamSpec::hertz("high_cut_hz", "Cut above", RANGE, 18_000.0),
];

const LOW_CUT: usize = index(PARAMS, "low_cut");
const LOW: usize = index(PARAMS, "low_gain");
const MID_A: usize = index(PARAMS, "mid_a_gain");
const MID_B: usize = index(PARAMS, "mid_b_gain");
const HIGH: usize = index(PARAMS, "high_gain");
const HIGH_CUT: usize = index(PARAMS, "high_cut");
const BANDS: usize = 6;

type Params = Values<{ PARAMS.len() }>;

pub struct Eq {
    rate: f32,
    params: Params,
    now: Params,
    bands: [[Biquad; 2]; BANDS],
}

fn coefficients(p: &Params, rate: f32) -> [Coefficients; BANDS] {
    let cut = |on: usize, make: fn(f32, f32, f32) -> Coefficients| {
        if p.on(on) { make(p.get(on + 1), 0.707, rate) } else { Coefficients::default() }
    };
    [
        cut(LOW_CUT, Coefficients::high_pass),
        Coefficients::low_shelf(p.get(LOW + 1), p.get(LOW), rate),
        Coefficients::peak(p.get(MID_A + 1), p.get(MID_A + 2), p.get(MID_A), rate),
        Coefficients::peak(p.get(MID_B + 1), p.get(MID_B + 2), p.get(MID_B), rate),
        Coefficients::high_shelf(p.get(HIGH + 1), p.get(HIGH), rate),
        cut(HIGH_CUT, Coefficients::low_pass),
    ]
}

pub fn response(values: &[f32], hertz: f32, rate: f32) -> f32 {
    let mut params = Params::new(PARAMS);
    for (i, value) in values.iter().enumerate() {
        params.set(i, *value);
    }
    gain_to_db(coefficients(&params, rate).iter().map(|c| c.gain_at(hertz, rate)).product())
}

impl Eq {
    pub fn new(rate: f32) -> Self {
        let params = Params::new(PARAMS);
        let mut eq = Self { rate, params, now: params, bands: Default::default() };
        eq.apply();
        eq
    }

    fn apply(&mut self) {
        for (band, c) in self.bands.iter_mut().zip(coefficients(&self.now, self.rate)) {
            band.iter_mut().for_each(|b| b.coefficients = c);
        }
    }

    fn glide(&mut self) {
        let mut moved = false;
        for (i, spec) in PARAMS.iter().enumerate() {
            let (now, target) = (spec.to_unit(self.now.get(i)), spec.to_unit(self.params.get(i)));
            if now != target {
                moved = true;
                let next = now + (target - now) * 0.25;
                let close = (next - target).abs() < 1e-3;
                self.now.set(i, if close { self.params.get(i) } else { spec.from_unit(next) });
            }
        }
        if moved {
            self.apply();
        }
    }
}

impl Effect for Eq {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        self.now = self.params;
        self.apply();
        self.bands.iter_mut().flatten().for_each(Biquad::reset);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        for (left, right) in left.chunks_mut(64).zip(right.chunks_mut(64)) {
            self.glide();
            for [a, b] in &mut self.bands {
                if a.coefficients == Coefficients::default() {
                    continue;
                }
                left.iter_mut().for_each(|x| *x = a.next(*x));
                right.iter_mut().for_each(|x| *x = b.next(*x));
            }
        }
    }
}
