use crate::common::{DelayLine, db_to_gain, decay_factor};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::linear("gain", "Gain", (0.0, 30.0), 0.0, "dB"),
    ParamSpec::linear("ceiling", "Ceiling", (-24.0, 0.0), -0.3, "dB"),
    ParamSpec::new("release", "Release", (1.0, 1000.0), 80.0, "ms", crate::Scale::Log),
];

const GAIN: usize = index(PARAMS, "gain");
const CEILING: usize = index(PARAMS, "ceiling");
const RELEASE: usize = index(PARAMS, "release");
const LOOKAHEAD: f32 = 0.002;

pub struct Limiter {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    window: usize,
    delays: [DelayLine; 2],
    lowest: std::collections::VecDeque<(u64, f32)>,
    held: f32,
    history: Vec<f32>,
    sum: f64,
    time: u64,
}

pub fn latency(rate: f32) -> usize {
    (LOOKAHEAD * rate) as usize
}

impl Limiter {
    pub fn new(rate: f32) -> Self {
        let window = latency(rate) + 1;
        Self {
            rate,
            params: Values::new(PARAMS),
            window,
            delays: [DelayLine::new(window), DelayLine::new(window)],
            lowest: std::collections::VecDeque::with_capacity(window + 2),
            held: 1.0,
            history: vec![1.0; window],
            sum: window as f64,
            time: 0,
        }
    }

    fn gain_for(&mut self, needed: f32, release: f32) -> f32 {
        while self.lowest.back().is_some_and(|(_, g)| *g >= needed) {
            self.lowest.pop_back();
        }
        self.lowest.push_back((self.time, needed));
        while self.lowest.front().is_some_and(|(t, _)| t + self.window as u64 <= self.time) {
            self.lowest.pop_front();
        }
        let lowest = self.lowest.front().map_or(1.0, |(_, g)| *g);
        self.held = lowest.min(1.0 + (self.held - 1.0) * release);
        let at = (self.time % self.window as u64) as usize;
        self.sum += self.held as f64 - self.history[at] as f64;
        self.history[at] = self.held;
        self.time += 1;
        (self.sum / self.window as f64) as f32
    }
}

impl Effect for Limiter {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        self.delays.iter_mut().for_each(DelayLine::reset);
        self.lowest.clear();
        self.history.fill(1.0);
        (self.held, self.sum, self.time) = (1.0, self.window as f64, 0);
    }

    fn latency(&self) -> usize {
        self.window - 1
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, _: &Context) {
        let gain = db_to_gain(self.params.get(GAIN));
        let ceiling = db_to_gain(self.params.get(CEILING));
        let release = decay_factor(self.params.seconds(RELEASE), self.rate);
        for (l, r) in left.iter_mut().zip(right) {
            let (a, b) = (*l * gain, *r * gain);
            let peak = a.abs().max(b.abs());
            let reduction = self.gain_for(if peak > ceiling { ceiling / peak } else { 1.0 }, release);
            self.delays[0].push(a);
            self.delays[1].push(b);
            *l = (self.delays[0].read(self.window - 1) * reduction).clamp(-ceiling, ceiling);
            *r = (self.delays[1].read(self.window - 1) * reduction).clamp(-ceiling, ceiling);
        }
    }
}
