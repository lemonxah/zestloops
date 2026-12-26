use std::f32::consts::TAU;

use crate::common::{Smooth, Svf, wrap};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("type", "Type", &["Low pass", "Band pass", "High pass", "Notch"], 0),
    ParamSpec::hertz("cutoff", "Cutoff", (20.0, 20_000.0), 1200.0),
    ParamSpec::percent("resonance", "Resonance", 20.0),
    ParamSpec::linear("drive", "Drive", (0.0, 36.0), 0.0, "dB"),
    ParamSpec::hertz("rate", "LFO rate", (0.02, 20.0), 0.5),
    ParamSpec::percent("depth", "LFO depth", 0.0),
];

const TYPE: usize = index(PARAMS, "type");
const CUTOFF: usize = index(PARAMS, "cutoff");
const RESONANCE: usize = index(PARAMS, "resonance");
const DRIVE: usize = index(PARAMS, "drive");
const RATE: usize = index(PARAMS, "rate");
const DEPTH: usize = index(PARAMS, "depth");
const PART: usize = 16;

pub struct Filter {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    cutoff: Smooth,
    filters: [Svf; 2],
    phase: f32,
}

impl Filter {
    pub fn new(rate: f32) -> Self {
        let params = Values::new(PARAMS);
        let cutoff = Smooth::new(params.get(CUTOFF).log2(), rate / PART as f32);
        Self { rate, params, cutoff, filters: Default::default(), phase: 0.0 }
    }
}

impl Effect for Filter {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
        self.cutoff.set(self.params.get(CUTOFF).log2());
    }

    fn reset(&mut self) {
        self.cutoff.snap();
        self.filters.iter_mut().for_each(Svf::reset);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let p = &self.params;
        let q = 0.6 + p.part(RESONANCE).powi(2) * 16.0;
        let drive = 10f32.powf(p.get(DRIVE) / 20.0);
        let kind = p.whole(TYPE);
        for (left, right) in left.chunks_mut(PART).zip(right.chunks_mut(PART)) {
            let lfo = (self.phase * TAU).sin() * p.part(DEPTH) * 3.0;
            self.phase = wrap(self.phase + p.get(RATE) * PART as f32 / self.rate);
            let cutoff = 2f32.powf(self.cutoff.next() + lfo);
            for (side, filter) in [left, right].into_iter().zip(&mut self.filters) {
                filter.set(cutoff, q, self.rate);
                for x in side {
                    let driven = if drive > 1.001 { (*x * drive).tanh() / drive.sqrt() } else { *x };
                    let (low, band, high) = filter.next(driven);
                    *x = [low, band, high, low + high][kind];
                }
            }
        }
    }
}
