use crate::common::{Biquad, Coefficients, Finer, Smooth, db_to_gain};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("type", "Type", &["Soft", "Hard", "Tube", "Fold"], 0),
    ParamSpec::linear("drive", "Drive", (0.0, 48.0), 12.0, "dB"),
    ParamSpec::hertz("tone", "Tone", (200.0, 20_000.0), 12_000.0),
    ParamSpec::linear("output", "Output", (-36.0, 12.0), -6.0, "dB"),
];

const TYPE: usize = index(PARAMS, "type");
const DRIVE: usize = index(PARAMS, "drive");
const TONE: usize = index(PARAMS, "tone");
const OUTPUT: usize = index(PARAMS, "output");

#[derive(Default)]
struct Side {
    finer: Finer,
    tone: Biquad,
    block: Biquad,
}

pub struct Distortion {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    drive: Smooth,
    output: Smooth,
    sides: [Side; 2],
}

fn shape(kind: usize, x: f32) -> f32 {
    match kind {
        0 => x.tanh(),
        1 => x.clamp(-1.0, 1.0),
        2 => if x >= 0.0 { 1.0 - (-x).exp() } else { (x * 0.6).tanh() },
        _ => (x * std::f32::consts::FRAC_PI_2).sin(),
    }
}

impl Distortion {
    pub fn new(rate: f32) -> Self {
        let params = Values::new(PARAMS);
        let mut sides: [Side; 2] = Default::default();
        for side in &mut sides {
            side.finer.set(rate);
            side.block.coefficients = Coefficients::high_pass(8.0, 0.707, rate);
        }
        let drive = Smooth::new(db_to_gain(params.get(DRIVE)), rate);
        let output = Smooth::new(db_to_gain(params.get(OUTPUT)), rate);
        let mut new = Self { rate, params, drive, output, sides };
        new.set_tone();
        new
    }

    fn set_tone(&mut self) {
        let c = Coefficients::low_pass(self.params.get(TONE), 0.707, self.rate);
        self.sides.iter_mut().for_each(|s| s.tone.coefficients = c);
    }
}

impl Effect for Distortion {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.params.set(index, value) {
            self.drive.set(db_to_gain(self.params.get(DRIVE)));
            self.output.set(db_to_gain(self.params.get(OUTPUT)));
            if index == TONE {
                self.set_tone();
            }
        }
    }

    fn reset(&mut self) {
        self.drive.snap();
        self.output.snap();
        for side in &mut self.sides {
            side.finer.reset();
            side.tone.reset();
            side.block.reset();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let kind = self.params.whole(TYPE);
        for (l, r) in left.iter_mut().zip(right) {
            let (drive, output) = (self.drive.next(), self.output.next());
            for (x, side) in [l, r].into_iter().zip(&mut self.sides) {
                let y = side.finer.next(*x, |x| shape(kind, x * drive));
                *x = side.block.next(side.tone.next(y)) * output;
            }
        }
    }
}
