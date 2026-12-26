use crate::common::{DelayLine, Smooth};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Effect};

const LENGTHS: &[&str] = &["Off", "1/64", "1/32", "1/16 T", "1/16", "1/8 T", "1/8", "1/4", "1/2"];
const QUARTERS: [f32; 9] = [0.0, 0.0625, 0.125, 1.0 / 6.0, 0.25, 1.0 / 3.0, 0.5, 1.0, 2.0];

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("repeat", "Repeat", LENGTHS, 0),
    ParamSpec::toggle("reverse", "Reverse", false),
    ParamSpec::percent("hold", "Hold", 100.0),
    ParamSpec::percent("fade", "Fade per repeat", 0.0),
    ParamSpec::toggle("half", "Half speed", false),
    ParamSpec::toggle("stop", "Tape stop", false),
    ParamSpec::millis("stop_time", "Stop time", 4000.0, 700.0),
    ParamSpec::percent("mix", "Mix", 100.0),
];

const REPEAT: usize = index(PARAMS, "repeat");
const REVERSE: usize = index(PARAMS, "reverse");
const HOLD: usize = index(PARAMS, "hold");
const FADE: usize = index(PARAMS, "fade");
const HALF: usize = index(PARAMS, "half");
const STOP: usize = index(PARAMS, "stop");
const STOP_TIME: usize = index(PARAMS, "stop_time");
const MIX: usize = index(PARAMS, "mix");
const LONGEST: f32 = 6.5;
const EDGE: f32 = 0.002;

pub struct Stutter {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    loops: [Vec<f32>; 2],
    length: usize,
    at: usize,
    turn: usize,
    tape: [DelayLine; 2],
    lag: f32,
    speed: f32,
    repeats: Smooth,
    taped: Smooth,
}

impl Stutter {
    pub fn new(rate: f32) -> Self {
        let line = DelayLine::new((LONGEST * rate) as usize);
        let empty = vec![0.0; (LONGEST * rate) as usize];
        Self {
            rate,
            params: Values::new(PARAMS),
            loops: [empty.clone(), empty],
            length: 0,
            at: 0,
            turn: 0,
            tape: [line.clone(), line],
            lag: 0.0,
            speed: 1.0,
            repeats: Smooth::new(0.0, rate).with_time(EDGE, rate),
            taped: Smooth::new(0.0, rate).with_time(EDGE, rate),
        }
    }
}

impl Effect for Stutter {
    fn set_param(&mut self, index: usize, value: f32) {
        self.params.set(index, value);
    }

    fn reset(&mut self) {
        (self.length, self.at, self.turn, self.lag, self.speed) = (0, 0, 0, 0.0, 1.0);
        self.tape.iter_mut().for_each(DelayLine::reset);
        for smooth in [&mut self.repeats, &mut self.taped] {
            smooth.set(0.0);
            smooth.snap();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, context: &Context) {
        let p = &self.params;
        let quarters = QUARTERS[p.whole(REPEAT)];
        let wanted = ((quarters * 60.0 / context.bpm * self.rate) as usize).min(self.loops[0].len());
        if wanted == 0 {
            self.length = 0;
        } else if self.length == 0 {
            (self.length, self.at, self.turn) = (wanted, 0, 0);
        } else if wanted < self.length && self.turn > 0 {
            self.length = wanted;
            self.at %= wanted;
        }
        let edge = (EDGE * self.rate).max(1.0);
        let (hold, fade, mix) = (p.part(HOLD).max(0.02), 1.0 - p.part(FADE) * 0.6, p.part(MIX));
        let (reverse, stop, half) = (p.on(REVERSE), p.on(STOP), p.on(HALF));
        let slower = 1.0 / (p.seconds(STOP_TIME).max(0.01) * self.rate);
        let most = LONGEST * self.rate - 8.0;
        for (l, r) in left.iter_mut().zip(right) {
            let dry = [*l, *r];
            let mut now = dry;
            if self.length > 0 {
                if self.turn == 0 {
                    self.loops[0][self.at] = dry[0];
                    self.loops[1][self.at] = dry[1];
                }
                self.repeats.set(if self.turn > 0 || (reverse && self.at == self.length - 1) { 1.0 } else { 0.0 });
                let from = if reverse { self.length - 1 - self.at } else { self.at };
                let ends = self.length as f32 * hold;
                let near = (self.at as f32).min(ends - self.at as f32) / edge;
                let level = near.clamp(0.0, 1.0) * fade.powi(self.turn.min(200) as i32);
                let part = self.repeats.next();
                for side in 0..2 {
                    now[side] = dry[side] * (1.0 - part) + self.loops[side][from] * level * part;
                }
                self.at += 1;
                if self.at >= self.length {
                    self.at = 0;
                    self.turn += 1;
                }
            } else {
                self.repeats.set(0.0);
                let part = self.repeats.next();
                now = now.map(|x| x * (1.0 - part));
            }
            self.tape[0].push(now[0]);
            self.tape[1].push(now[1]);
            let goal = if stop { 0.0 } else if half { 0.5 } else { 1.0 };
            self.speed = if stop { (self.speed - slower).max(goal) } else { goal };
            let on = stop || half;
            self.taped.set(if on { 1.0 } else { 0.0 });
            let part = self.taped.next();
            if on {
                self.lag += 1.0 - self.speed;
                if self.lag > most {
                    self.lag = if half { 0.0 } else { most };
                }
            } else if self.taped.is_settled() {
                self.lag = 0.0;
            }
            if part > 1e-4 {
                let level = if stop { (self.speed * 12.0).min(1.0) } else { 1.0 };
                for (x, tape) in now.iter_mut().zip(&self.tape) {
                    *x = *x * (1.0 - part) + tape.read_between(self.lag) * part * level;
                }
            }
            *l = dry[0] + (now[0] - dry[0]) * mix;
            *r = dry[1] + (now[1] - dry[1]) * mix;
        }
    }
}
