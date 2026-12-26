use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::linear("bits", "Bits", (1.0, 16.0), 8.0, ""),
    ParamSpec::hertz("rate", "Sample rate", (200.0, 48_000.0), 12_000.0),
    ParamSpec::percent("mix", "Mix", 100.0),
];

const BITS: usize = index(PARAMS, "bits");
const RATE: usize = index(PARAMS, "rate");
const MIX: usize = index(PARAMS, "mix");

pub struct Crusher {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    held: [f32; 2],
    phase: f32,
}

impl Crusher {
    pub fn new(rate: f32) -> Self {
        Self { rate, params: Values::new(PARAMS), held: [0.0; 2], phase: 1.0 }
    }
}

impl Effect for Crusher {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        (self.held, self.phase) = ([0.0; 2], 1.0);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let levels = 2f32.powf(self.params.get(BITS) - 1.0);
        let step = (self.params.get(RATE) / self.rate).min(1.0);
        let mix = self.params.part(MIX);
        for (l, r) in left.iter_mut().zip(right) {
            self.phase += step;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                self.held = [*l, *r].map(|x| (x * levels).round() / levels);
            }
            *l += (self.held[0] - *l) * mix;
            *r += (self.held[1] - *r) * mix;
        }
    }
}
