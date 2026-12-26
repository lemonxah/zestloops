use crate::common::{Biquad, Coefficients, Finer, OnePole, db_to_gain};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

const CABINETS: &[&str] = &["Off", "Small", "Stack", "Bass", "Radio"];

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::percent("drive", "Drive", 45.0),
    ParamSpec::percent("tight", "Tight", 30.0),
    ParamSpec::linear("bass", "Bass", (-15.0, 15.0), 0.0, "dB"),
    ParamSpec::linear("middle", "Middle", (-15.0, 15.0), 0.0, "dB"),
    ParamSpec::linear("treble", "Treble", (-15.0, 15.0), 0.0, "dB"),
    ParamSpec::percent("power", "Power stage", 30.0),
    ParamSpec::choice("cabinet", "Cabinet", CABINETS, 2),
    ParamSpec::linear("level", "Level", (-30.0, 12.0), 0.0, "dB"),
    ParamSpec::percent("mix", "Mix", 100.0),
];

const DRIVE: usize = index(PARAMS, "drive");
const TIGHT: usize = index(PARAMS, "tight");
const BASS: usize = index(PARAMS, "bass");
const MIDDLE: usize = index(PARAMS, "middle");
const TREBLE: usize = index(PARAMS, "treble");
const POWER: usize = index(PARAMS, "power");
const CABINET: usize = index(PARAMS, "cabinet");
const LEVEL: usize = index(PARAMS, "level");
const MIX: usize = index(PARAMS, "mix");

#[derive(Clone, Copy, Default)]
struct Side {
    tight: Biquad,
    finer: Finer,
    tone: [Biquad; 3],
    cabinet: [Biquad; 5],
    dc: OnePole,
}

pub struct Amp {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    sides: [Side; 2],
}

impl Amp {
    pub fn new(rate: f32) -> Self {
        let mut new = Self { rate, params: Values::new(PARAMS), sides: [Side::default(); 2] };
        new.set_filters();
        new
    }

    fn set_filters(&mut self) {
        let (p, rate) = (&self.params, self.rate);
        let tight = Coefficients::high_pass(40.0 + p.part(TIGHT) * 360.0, 0.707, rate);
        let tone = [
            Coefficients::low_shelf(160.0, p.get(BASS), rate),
            Coefficients::peak(650.0, 0.7, p.get(MIDDLE), rate),
            Coefficients::high_shelf(2500.0, p.get(TREBLE), rate),
        ];
        let flat = Coefficients::default();
        let cabinet = match p.whole(CABINET) {
            0 => [flat; 5],
            1 => [
                Coefficients::high_pass(120.0, 0.9, rate),
                Coefficients::peak(450.0, 1.0, 3.0, rate),
                Coefficients::peak(2200.0, 1.2, 5.0, rate),
                Coefficients::low_pass(5200.0, 0.8, rate),
                Coefficients::low_pass(6500.0, 0.6, rate),
            ],
            2 => [
                Coefficients::high_pass(75.0, 1.1, rate),
                Coefficients::peak(115.0, 1.2, 4.0, rate),
                Coefficients::peak(420.0, 0.9, -4.0, rate),
                Coefficients::peak(2900.0, 1.1, 5.5, rate),
                Coefficients::low_pass(4700.0, 0.8, rate),
            ],
            3 => [
                Coefficients::high_pass(38.0, 0.9, rate),
                Coefficients::peak(85.0, 1.0, 4.5, rate),
                Coefficients::peak(500.0, 0.8, -3.0, rate),
                Coefficients::peak(1400.0, 1.2, 2.0, rate),
                Coefficients::low_pass(3300.0, 0.7, rate),
            ],
            _ => [
                Coefficients::high_pass(420.0, 0.9, rate),
                Coefficients::high_pass(380.0, 0.7, rate),
                Coefficients::peak(1500.0, 1.5, 7.0, rate),
                Coefficients::low_pass(3000.0, 0.9, rate),
                Coefficients::low_pass(3600.0, 0.7, rate),
            ],
        };
        for side in &mut self.sides {
            side.tight.coefficients = tight;
            side.finer.set(rate);
            side.tone.iter_mut().zip(tone).for_each(|(f, c)| f.coefficients = c);
            side.cabinet.iter_mut().zip(cabinet).for_each(|(f, c)| f.coefficients = c);
            side.dc.set(12.0, rate);
        }
    }
}

impl Effect for Amp {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.params.set(index, value) && matches!(index, TIGHT | BASS | MIDDLE | TREBLE | CABINET) {
            self.set_filters();
        }
    }

    fn reset(&mut self) {
        for side in &mut self.sides {
            side.tone.iter_mut().chain(&mut side.cabinet).for_each(Biquad::reset);
            side.finer.reset();
            side.tight.reset();
            side.dc.reset();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let p = &self.params;
        let drive = db_to_gain(p.part(DRIVE) * 54.0);
        let even = 0.12 + p.part(DRIVE) * 0.15;
        let power = db_to_gain(p.part(POWER) * 18.0);
        let level = db_to_gain(p.get(LEVEL) - 6.0) * (1.0 + p.part(DRIVE) * -0.35);
        let mix = p.part(MIX);
        for (side, data) in self.sides.iter_mut().zip([left, right]) {
            for x in data.iter_mut() {
                let input = side.tight.next(*x);
                let out = side.finer.next(input, |x| {
                    let first = (x * drive + even).tanh() - even.tanh();
                    (first * power).tanh() / power.tanh().max(0.5)
                });
                let out = out - side.dc.low(out);
                let out = side.tone.iter_mut().chain(&mut side.cabinet).fold(out, |x, f| f.next(x));
                *x += (out * level - *x) * mix;
            }
        }
    }
}
