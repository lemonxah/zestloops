use crate::common::{Biquad, Coefficients, DelayLine, Smooth};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const TIMES: &[&str] = &["Free", "1/32", "1/16 T", "1/16", "1/8 T", "1/16 D", "1/8", "1/4 T", "1/8 D", "1/4", "1/4 D", "1/2", "1/1"];
pub const QUARTERS: [f32; 13] =
    [0.0, 0.125, 1.0 / 6.0, 0.25, 1.0 / 3.0, 0.375, 0.5, 2.0 / 3.0, 0.75, 1.0, 1.5, 2.0, 4.0];

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("sync", "Time", TIMES, 8),
    ParamSpec::new("time", "Free time", (1.0, 4000.0), 350.0, "ms", crate::Scale::Log),
    ParamSpec::linear("feedback", "Feedback", (0.0, 110.0), 40.0, "%"),
    ParamSpec::toggle("pingpong", "Ping-pong", false),
    ParamSpec::hertz("low_cut", "Low cut", (20.0, 5000.0), 120.0),
    ParamSpec::hertz("high_cut", "High cut", (200.0, 20_000.0), 7000.0),
    ParamSpec::percent("mix", "Mix", 30.0),
];

const SYNC: usize = index(PARAMS, "sync");
const TIME: usize = index(PARAMS, "time");
const FEEDBACK: usize = index(PARAMS, "feedback");
const PINGPONG: usize = index(PARAMS, "pingpong");
const LOW_CUT: usize = index(PARAMS, "low_cut");
const HIGH_CUT: usize = index(PARAMS, "high_cut");
const MIX: usize = index(PARAMS, "mix");
const LONGEST: f32 = 12.0;

pub struct Delay {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    lines: [DelayLine; 2],
    filters: [[Biquad; 2]; 2],
    time: Smooth,
    started: bool,
}

impl Delay {
    pub fn new(rate: f32) -> Self {
        let line = DelayLine::new((LONGEST * rate) as usize);
        let mut time = Smooth::new(0.0, rate / 20.0);
        time.set(0.3 * rate);
        let mut new = Self {
            rate,
            params: Values::new(PARAMS),
            lines: [line.clone(), line],
            filters: Default::default(),
            time,
            started: false,
        };
        new.set_filters();
        new
    }

    fn set_filters(&mut self) {
        let low = Coefficients::high_pass(self.params.get(LOW_CUT), 0.707, self.rate);
        let high = Coefficients::low_pass(self.params.get(HIGH_CUT), 0.707, self.rate);
        for [a, b] in &mut self.filters {
            (a.coefficients, b.coefficients) = (low, high);
        }
    }
}

impl Effect for Delay {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.params.set(index, value) && (index == LOW_CUT || index == HIGH_CUT) {
            self.set_filters();
        }
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(DelayLine::reset);
        self.filters.iter_mut().flatten().for_each(Biquad::reset);
        self.started = false;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, context: &Context) {
        let p = &self.params;
        let quarters = QUARTERS[p.whole(SYNC)];
        let seconds = if quarters > 0.0 { quarters * 60.0 / context.bpm } else { p.seconds(TIME) };
        self.time.set((seconds.min(LONGEST) * self.rate).max(1.0));
        if !self.started {
            self.time.snap();
            self.started = true;
        }
        let (feedback, mix, pingpong) = (p.part(FEEDBACK), p.part(MIX), p.on(PINGPONG));
        let dry = (2.0 * (1.0 - mix)).min(1.0);
        let wet = (2.0 * mix).min(1.0);
        for (l, r) in left.iter_mut().zip(right) {
            let time = self.time.next() - 1.0;
            let echo = [self.lines[0].read_between(time), self.lines[1].read_between(time)];
            let mut back = [0.0; 2];
            for side in 0..2 {
                let [low, high] = &mut self.filters[side];
                back[side] = high.next(low.next(echo[side])) * feedback;
                back[side] = if back[side].abs() > 0.8 { back[side].tanh() * 1.2 } else { back[side] };
            }
            if pingpong {
                self.lines[0].push((*l + *r) * 0.5 + back[1]);
                self.lines[1].push(back[0]);
            } else {
                self.lines[0].push(*l + back[0]);
                self.lines[1].push(*r + back[1]);
            }
            *l = *l * dry + echo[0] * wet;
            *r = *r * dry + echo[1] * wet;
        }
    }
}
