use crate::common::Smooth;
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

const LENGTHS: &[&str] = &["1/32", "1/16", "1/8", "1/4"];
pub const COUNT: usize = 16;

const fn step(id: &'static str, name: &'static str, value: f32) -> ParamSpec {
    ParamSpec::percent(id, name, value)
}

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("length", "Step", LENGTHS, 1),
    ParamSpec::integer("count", "Steps", (2.0, 16.0), 16.0, ""),
    ParamSpec::percent("hold", "Hold", 100.0),
    ParamSpec::percent("smooth", "Smooth", 15.0),
    ParamSpec::percent("mix", "Mix", 100.0),
    step("s1", "1", 100.0),
    step("s2", "2", 0.0),
    step("s3", "3", 100.0),
    step("s4", "4", 0.0),
    step("s5", "5", 100.0),
    step("s6", "6", 0.0),
    step("s7", "7", 100.0),
    step("s8", "8", 0.0),
    step("s9", "9", 100.0),
    step("s10", "10", 0.0),
    step("s11", "11", 100.0),
    step("s12", "12", 0.0),
    step("s13", "13", 100.0),
    step("s14", "14", 0.0),
    step("s15", "15", 100.0),
    step("s16", "16", 0.0),
];

const LENGTH: usize = index(PARAMS, "length");
const STEPS: usize = index(PARAMS, "count");
const HOLD: usize = index(PARAMS, "hold");
const SMOOTH: usize = index(PARAMS, "smooth");
const MIX: usize = index(PARAMS, "mix");
pub const FIRST: usize = index(PARAMS, "s1");

pub struct Steps {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    quarter: f64,
    gain: Smooth,
}

impl Steps {
    pub fn new(rate: f32) -> Self {
        Self { rate, params: Values::new(PARAMS), quarter: 0.0, gain: Smooth::new(1.0, rate) }
    }
}

impl Effect for Steps {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        self.quarter = 0.0;
        self.gain.set(1.0);
        self.gain.snap();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, context: &Context) {
        let p = &self.params;
        if context.playing {
            self.quarter = context.quarter;
        }
        let length = 0.125 * (1 << p.whole(LENGTH)) as f64;
        let forward = (context.bpm / 60.0 / self.rate) as f64;
        let count = p.whole(STEPS).max(1);
        let (hold, mix) = (p.part(HOLD) as f64, p.part(MIX));
        let mut gain = self.gain.with_time(0.0005 + p.part(SMOOTH).powi(2) * 0.1, self.rate);
        for (l, r) in left.iter_mut().zip(right) {
            let at = self.quarter / length + 1e-9;
            let level = p.part(FIRST + at as usize % count);
            gain.set(if at.fract() <= hold { level } else { 0.0 });
            let now = 1.0 - mix + mix * gain.next();
            *l *= now;
            *r *= now;
            self.quarter += forward;
        }
        self.gain = gain;
    }
}
