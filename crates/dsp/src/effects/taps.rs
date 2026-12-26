use crate::common::{DelayLine, OnePole, Smooth, pan_gains};
use crate::effects::delay::{QUARTERS, TIMES};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

const SHAPES: &[&str] = &["Even", "Falling", "Rising", "Hill"];
const SIDES: &[&str] = &["Middle", "Left and right", "Left to right", "Right to left"];

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("sync", "Time", TIMES, 3),
    ParamSpec::new("time", "Free time", (5.0, 1000.0), 120.0, "ms", crate::Scale::Log),
    ParamSpec::integer("taps", "Taps", (1.0, 16.0), 6.0, ""),
    ParamSpec::choice("shape", "Levels", SHAPES, 1),
    ParamSpec::choice("sides", "Sides", SIDES, 1),
    ParamSpec::linear("push", "Spacing", (-100.0, 100.0), 0.0, "%"),
    ParamSpec::percent("feedback", "Feedback", 0.0),
    ParamSpec::hertz("high_cut", "High cut", (200.0, 20_000.0), 9000.0),
    ParamSpec::percent("mix", "Mix", 35.0),
];

const SYNC: usize = index(PARAMS, "sync");
const TIME: usize = index(PARAMS, "time");
const TAPS: usize = index(PARAMS, "taps");
const SHAPE: usize = index(PARAMS, "shape");
const SIDE: usize = index(PARAMS, "sides");
const PUSH: usize = index(PARAMS, "push");
const FEEDBACK: usize = index(PARAMS, "feedback");
const HIGH_CUT: usize = index(PARAMS, "high_cut");
const MIX: usize = index(PARAMS, "mix");
const LONGEST: f32 = 16.0;
const MOST: usize = 16;

pub struct Taps {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    lines: [DelayLine; 2],
    filters: [OnePole; 2],
    places: [Smooth; MOST],
    started: bool,
}

impl Taps {
    pub fn new(rate: f32) -> Self {
        let line = DelayLine::new((LONGEST * rate) as usize);
        let places = [Smooth::new(0.0, rate / 20.0); MOST];
        Self { rate, params: Values::new(PARAMS), lines: [line.clone(), line], filters: Default::default(), places, started: false }
    }
}

impl Effect for Taps {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(DelayLine::reset);
        self.filters = Default::default();
        self.started = false;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, context: &Context) {
        let p = &self.params;
        let quarters = QUARTERS[p.whole(SYNC)];
        let seconds = if quarters > 0.0 { quarters * 60.0 / context.bpm } else { p.seconds(TIME) };
        let count = p.whole(TAPS).max(1);
        let time = (seconds.min(LONGEST / count as f32) * self.rate).max(1.0);
        let bend = 2f32.powf(-p.part(PUSH));
        let mut taps = [(0.0f32, 0.0f32); MOST];
        for (i, tap) in taps.iter_mut().enumerate() {
            let i = i.min(count - 1);
            let along = if count > 1 { i as f32 / (count - 1) as f32 } else { 0.0 };
            let level = match p.whole(SHAPE) {
                0 => 0.8,
                1 => 1.0 - along * 0.85,
                2 => 0.15 + along * 0.85,
                _ => 0.2 + 0.8 * (along * std::f32::consts::PI).sin(),
            };
            let pan = match p.whole(SIDE) {
                0 => 0.0,
                1 if i % 2 == 0 => -0.8,
                1 => 0.8,
                2 => along * 2.0 - 1.0,
                _ => 1.0 - along * 2.0,
            };
            let (a, b) = pan_gains(pan);
            *tap = (a * level, b * level);
        }
        for (i, place) in self.places.iter_mut().enumerate() {
            place.set(((i.min(count - 1) as f32 + 1.0) / count as f32).powf(bend) * count as f32 * time - 1.0);
            if !self.started || i >= count {
                place.snap();
            }
        }
        self.started = true;
        let (feedback, mix) = (p.part(FEEDBACK) * 0.95, p.part(MIX));
        let (dry, wet) = ((2.0 * (1.0 - mix)).min(1.0), (2.0 * mix).min(1.0));
        self.filters.iter_mut().for_each(|f| f.set(p.get(HIGH_CUT), self.rate));
        for (l, r) in left.iter_mut().zip(right) {
            let mut out = (0.0, 0.0);
            let mut last = [0.0; 2];
            for ((a, b), place) in taps.iter().zip(&mut self.places).take(count) {
                let at = place.next().max(0.0);
                last = [self.lines[0].read_between(at), self.lines[1].read_between(at)];
                out.0 += last[0] * a;
                out.1 += last[1] * b;
            }
            self.lines[0].push(self.filters[0].low(*l + (last[0] * feedback).clamp(-2.0, 2.0)));
            self.lines[1].push(self.filters[1].low(*r + (last[1] * feedback).clamp(-2.0, 2.0)));
            *l = *l * dry + out.0 * wet;
            *r = *r * dry + out.1 * wet;
        }
    }
}
