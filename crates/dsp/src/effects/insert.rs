use crate::params::ParamSpec;
use crate::{Context, Effect};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::linear("send", "Send", (-60.0, 12.0), 0.0, "dB"),
    ParamSpec::linear("return", "Return", (-60.0, 12.0), 0.0, "dB"),
    ParamSpec::integer("delay", "Round trip", (0.0, 65_536.0), 0.0, "frames"),
];

pub struct Through;

impl Effect for Through {
    fn set_param(&mut self, _: usize, _: f32) {}

    fn reset(&mut self) {}

    fn process(&mut self, _: &mut [f32], _: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {}
}
