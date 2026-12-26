use crate::common::{DelayLine, wrap};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::integer("semitones", "Pitch", (-24.0, 24.0), 7.0, "st"),
    ParamSpec::linear("fine", "Fine", (-100.0, 100.0), 0.0, "ct"),
    ParamSpec::linear("window", "Window", (15.0, 150.0), 60.0, "ms"),
    ParamSpec::percent("feedback", "Feedback", 0.0),
    ParamSpec::percent("mix", "Mix", 50.0),
];

const SEMITONES: usize = index(PARAMS, "semitones");
const FINE: usize = index(PARAMS, "fine");
const WINDOW: usize = index(PARAMS, "window");
const FEEDBACK: usize = index(PARAMS, "feedback");
const MIX: usize = index(PARAMS, "mix");

pub struct Pitch {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    lines: [DelayLine; 2],
    phase: f32,
    last: [f32; 2],
}

impl Pitch {
    pub fn new(rate: f32) -> Self {
        let line = DelayLine::new((0.16 * rate) as usize);
        Self { rate, params: Values::new(PARAMS), lines: [line.clone(), line], phase: 0.0, last: [0.0; 2] }
    }
}

impl Effect for Pitch {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(DelayLine::reset);
        self.last = [0.0; 2];
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let p = &self.params;
        let ratio = 2f32.powf((p.get(SEMITONES) + p.get(FINE) * 0.01) / 12.0);
        let window = p.seconds(WINDOW) * self.rate;
        let step = (1.0 - ratio) / window;
        let (feedback, mix) = (p.part(FEEDBACK) * 0.9, p.part(MIX));
        for (l, r) in left.iter_mut().zip(right) {
            let phases = [self.phase, wrap(self.phase + 0.5)];
            self.phase = wrap(self.phase + step + 1.0);
            for (side, x) in [l, r].into_iter().enumerate() {
                self.lines[side].push(*x + self.last[side] * feedback);
                let read = |phase: f32| {
                    let fade = (phase * std::f32::consts::PI).sin().powi(2);
                    self.lines[side].read_between(1.0 + phase * window) * fade
                };
                let wet = read(phases[0]) + read(phases[1]);
                self.last[side] = wet.clamp(-2.0, 2.0);
                *x += (wet - *x) * mix;
            }
        }
    }
}
