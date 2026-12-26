use crate::common::{Biquad, Coefficients, DelayLine};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::percent("size", "Size", 55.0),
    ParamSpec::new("decay", "Decay", (0.2, 20.0), 2.2, "s", crate::Scale::Log),
    ParamSpec::hertz("damping", "Damping", (500.0, 20_000.0), 6000.0),
    ParamSpec::hertz("low_cut", "Low cut", (20.0, 1000.0), 150.0),
    ParamSpec::linear("predelay", "Pre-delay", (0.0, 200.0), 12.0, "ms"),
    ParamSpec::percent("width", "Width", 100.0),
    ParamSpec::percent("mix", "Mix", 25.0),
];

const SIZE: usize = index(PARAMS, "size");
const DECAY: usize = index(PARAMS, "decay");
const DAMPING: usize = index(PARAMS, "damping");
const LOW_CUT: usize = index(PARAMS, "low_cut");
const PREDELAY: usize = index(PARAMS, "predelay");
const WIDTH: usize = index(PARAMS, "width");
const MIX: usize = index(PARAMS, "mix");
const LINES: usize = 8;
const LENGTHS: [f32; LINES] = [0.0297, 0.0371, 0.0411, 0.0437, 0.0533, 0.0617, 0.0683, 0.0797];
const DIFFUSERS: [f32; 4] = [0.0047, 0.0036, 0.0127, 0.0093];

struct Diffuser {
    line: DelayLine,
    length: usize,
}

impl Diffuser {
    fn next(&mut self, x: f32) -> f32 {
        let delayed = self.line.read(self.length - 1);
        let input = x - 0.62 * delayed;
        self.line.push(input);
        delayed + 0.62 * input
    }
}

pub struct Reverb {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    lines: [DelayLine; LINES],
    lengths: [f32; LINES],
    now: [f32; LINES],
    gains: [f32; LINES],
    damp: [f32; LINES],
    keep: f32,
    diffusers: [[Diffuser; 4]; 2],
    predelay: [DelayLine; 2],
    cuts: [Biquad; 2],
}

impl Reverb {
    pub fn new(rate: f32) -> Self {
        let diffuser = |seconds: f32| {
            let length = (seconds * rate) as usize + 1;
            Diffuser { line: DelayLine::new(length), length }
        };
        let mut new = Self {
            rate,
            params: Values::new(PARAMS),
            lines: std::array::from_fn(|i| DelayLine::new((LENGTHS[i] * 2.2 * rate) as usize + 8)),
            lengths: [0.0; LINES],
            now: [0.0; LINES],
            gains: [0.0; LINES],
            damp: [0.0; LINES],
            keep: 0.0,
            diffusers: std::array::from_fn(|side| DIFFUSERS.map(|s| diffuser(s * (1.0 + side as f32 * 0.07)))),
            predelay: std::array::from_fn(|_| DelayLine::new((0.21 * rate) as usize)),
            cuts: Default::default(),
        };
        new.update();
        new.now = new.lengths;
        new
    }

    fn update(&mut self) {
        let scale = 0.35 + self.params.part(SIZE) * 1.75;
        for i in 0..LINES {
            self.lengths[i] = LENGTHS[i] * scale * self.rate;
            self.gains[i] = 10f32.powf(-3.0 * LENGTHS[i] * scale / self.params.get(DECAY));
        }
        self.keep = (-std::f32::consts::TAU * self.params.get(DAMPING) / self.rate).exp();
        let c = Coefficients::high_pass(self.params.get(LOW_CUT), 0.707, self.rate);
        self.cuts.iter_mut().for_each(|f| f.coefficients = c);
    }
}

impl Effect for Reverb {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.params.set(index, value) {
            self.update();
        }
    }

    fn reset(&mut self) {
        self.lines.iter_mut().chain(&mut self.predelay).for_each(DelayLine::reset);
        self.diffusers.iter_mut().flatten().for_each(|d| d.line.reset());
        self.cuts.iter_mut().for_each(Biquad::reset);
        self.damp = [0.0; LINES];
        self.now = self.lengths;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let mix = self.params.part(MIX);
        let (dry, wet) = ((2.0 * (1.0 - mix)).min(1.0), (2.0 * mix).min(1.0));
        let width = self.params.part(WIDTH);
        let predelay = (self.params.seconds(PREDELAY) * self.rate) as usize;
        for (l, r) in left.iter_mut().zip(right) {
            let mut input = [0.0; 2];
            for (side, x) in [*l, *r].into_iter().enumerate() {
                self.predelay[side].push(self.cuts[side].next(x));
                let start = self.predelay[side].read(predelay);
                input[side] = self.diffusers[side].iter_mut().fold(start, |x, d| d.next(x));
            }
            let mut out = [0.0; LINES];
            for i in 0..LINES {
                self.now[i] += (self.lengths[i] - self.now[i]) * 0.0004;
                let x = self.lines[i].read_between(self.now[i] - 1.0) * self.gains[i];
                self.damp[i] = x + (self.damp[i] - x) * self.keep;
                out[i] = self.damp[i];
            }
            let shared = out.iter().sum::<f32>() * (2.0 / LINES as f32);
            for (i, line) in self.lines.iter_mut().enumerate() {
                line.push(out[i] - shared + input[i % 2] * 0.5);
            }
            let a = out[0] - out[2] + out[4] - out[6];
            let b = out[1] - out[3] + out[5] - out[7];
            let (middle, side) = ((a + b) * 0.35, (a - b) * 0.35 * width);
            *l = *l * dry + (middle + side) * wet;
            *r = *r * dry + (middle - side) * wet;
        }
    }
}
