use crate::common::{db_to_gain, decay_factor, gain_to_db};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::linear("attack", "Attack", (-100.0, 100.0), 0.0, "%"),
    ParamSpec::linear("sustain", "Sustain", (-100.0, 100.0), 0.0, "%"),
    ParamSpec::linear("output", "Output", (-24.0, 12.0), 0.0, "dB"),
];

const ATTACK: usize = index(PARAMS, "attack");
const SUSTAIN: usize = index(PARAMS, "sustain");
const OUTPUT: usize = index(PARAMS, "output");

#[derive(Clone, Copy, Default)]
struct Follower(f32);

impl Follower {
    fn next(&mut self, x: f32, up: f32, down: f32) -> f32 {
        self.0 = x + (self.0 - x) * if x > self.0 { up } else { down };
        self.0
    }
}

pub struct Transient {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    fast: Follower,
    slow: Follower,
    long: Follower,
    gain: f32,
}

impl Transient {
    pub fn new(rate: f32) -> Self {
        let zero = Follower::default();
        Self { rate, params: Values::new(PARAMS), fast: zero, slow: zero, long: zero, gain: 0.0 }
    }
}

impl Effect for Transient {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        (self.fast, self.slow, self.long, self.gain) = Default::default();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let p = &self.params;
        let keep = |seconds: f32| decay_factor(seconds, self.rate);
        let (quick, slow, fall, long) = (keep(0.0008), keep(0.03), keep(0.06), keep(0.6));
        let settle = keep(0.001);
        let (attack, sustain, output) = (p.part(ATTACK), p.part(SUSTAIN), p.get(OUTPUT));
        for (l, r) in left.iter_mut().zip(right) {
            let level = l.abs().max(r.abs());
            let fast = gain_to_db(self.fast.next(level, quick, fall).max(1e-4));
            let late = gain_to_db(self.slow.next(level, slow, fall).max(1e-4));
            let tail = gain_to_db(self.long.next(level, quick, long).max(1e-4));
            let wanted = (fast - late).clamp(0.0, 18.0) * attack + (tail - fast).clamp(0.0, 18.0) * sustain;
            self.gain = wanted + (self.gain - wanted) * settle;
            let gain = db_to_gain(self.gain + output);
            *l *= gain;
            *r *= gain;
        }
    }
}
