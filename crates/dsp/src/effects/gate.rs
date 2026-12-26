use crate::common::{db_to_gain, decay_factor};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::linear("threshold", "Threshold", (-80.0, 0.0), -40.0, "dB"),
    ParamSpec::linear("range", "Range", (-80.0, 0.0), -80.0, "dB"),
    ParamSpec::new("attack", "Attack", (0.05, 100.0), 0.5, "ms", crate::Scale::Log),
    ParamSpec::millis("hold", "Hold", 1000.0, 30.0),
    ParamSpec::new("release", "Release", (1.0, 2000.0), 80.0, "ms", crate::Scale::Log),
];

const THRESHOLD: usize = index(PARAMS, "threshold");
const RANGE: usize = index(PARAMS, "range");
const ATTACK: usize = index(PARAMS, "attack");
const HOLD: usize = index(PARAMS, "hold");
const RELEASE: usize = index(PARAMS, "release");

pub struct Gate {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    gain: f32,
    hold: u32,
}

impl Gate {
    pub fn new(rate: f32) -> Self {
        Self { rate, params: Values::new(PARAMS), gain: 0.0, hold: 0 }
    }
}

impl Effect for Gate {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        (self.gain, self.hold) = (0.0, 0);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>, _: &Context) {
        let p = &self.params;
        let threshold = db_to_gain(p.get(THRESHOLD));
        let closed = if p.get(RANGE) <= -80.0 { 0.0 } else { db_to_gain(p.get(RANGE)) };
        let attack = decay_factor(p.seconds(ATTACK), self.rate);
        let release = decay_factor(p.seconds(RELEASE), self.rate);
        let hold = (p.seconds(HOLD) * self.rate) as u32;
        for i in 0..left.len() {
            let (a, b) = key.map_or((left[i], right[i]), |(l, r)| (l[i], r[i]));
            if a.abs().max(b.abs()) >= threshold {
                self.hold = hold.max(1);
            } else {
                self.hold = self.hold.saturating_sub(1);
            }
            let (target, keep) = if self.hold > 0 { (1.0, attack) } else { (closed, release) };
            self.gain = target + (self.gain - target) * keep;
            left[i] *= self.gain;
            right[i] *= self.gain;
        }
    }
}
