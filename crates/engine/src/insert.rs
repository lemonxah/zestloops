use zeststepper_dsp::common::{Smooth, db_to_gain};

use crate::graph::{PORT_FRAMES, Stereo};

pub const KIND: &str = "insert";
pub const DELAY: &str = "delay";

const QUIET: f32 = 0.25;
const LISTEN: f32 = 1.5;
const CLICK: f32 = 0.5;
const FAINTEST: f32 = 1e-3;

#[derive(Clone, Copy, PartialEq)]
enum Test {
    Off,
    Quiet(usize),
    Listen,
}

pub struct Insert {
    pub send: Stereo,
    pub back: Stereo,
    levels: [Smooth; 2],
    wet: Smooth,
    test: Test,
    heard: Vec<f32>,
    quiet: usize,
}

impl Insert {
    pub fn new(rate: f32) -> Self {
        let long = || -> Stereo { [vec![0.0; PORT_FRAMES].into(), vec![0.0; PORT_FRAMES].into()] };
        Self {
            send: long(),
            back: long(),
            levels: [Smooth::new(1.0, rate); 2],
            wet: Smooth::new(0.0, rate),
            test: Test::Off,
            heard: Vec::with_capacity((rate * LISTEN) as usize),
            quiet: (rate * QUIET) as usize,
        }
    }

    pub fn set_param(&mut self, index: usize, value: f32) {
        if let Some(level) = self.levels.get_mut(index) {
            level.set(if value <= -59.9 { 0.0 } else { db_to_gain(value) });
        }
    }

    pub fn hear(&mut self, left: &[f32], right: &[f32], is_fed: bool) {
        for (to, from) in self.back.iter_mut().zip([left, right]) {
            to.iter_mut().zip(from).for_each(|(to, from)| *to = *from);
        }
        self.wet.set(is_fed as u32 as f32);
    }

    pub fn measure(&mut self) {
        self.test = Test::Quiet(self.quiet);
    }

    pub fn result(&mut self) -> Option<Option<u32>> {
        if self.test != Test::Listen || self.heard.len() < self.heard.capacity() {
            return None;
        }
        self.test = Test::Off;
        let peak = self.heard.iter().fold(0.0f32, |a, x| a.max(*x));
        let first = self.heard.iter().position(|x| *x >= peak * 0.5);
        Some(first.filter(|_| peak > FAINTEST).map(|at| at as u32))
    }

    fn click(&mut self, back: f32) -> f32 {
        match &mut self.test {
            Test::Quiet(0) => {
                self.test = Test::Listen;
                self.heard.clear();
                self.heard.push(0.0);
                CLICK
            }
            Test::Quiet(left) => {
                *left -= 1;
                0.0
            }
            Test::Listen if self.heard.len() < self.heard.capacity() => {
                self.heard.push(back.abs());
                0.0
            }
            Test::Listen | Test::Off => 0.0,
        }
    }

    pub fn rest(&mut self, at: usize, frames: usize) {
        for side in &mut self.send {
            if let Some(part) = side.get_mut(at..at + frames) {
                part.fill(0.0);
            }
        }
    }

    pub fn process(&mut self, at: usize, left: &mut [f32], right: &mut [f32], dry: &Stereo) {
        for i in 0..left.len() {
            let place = at + i;
            if place >= PORT_FRAMES {
                (left[i], right[i]) = (dry[0][i], dry[1][i]);
                continue;
            }
            let back = [self.back[0][place], self.back[1][place]];
            let [out, home] = &mut self.levels;
            let (out, home) = (out.next(), home.next());
            if self.test == Test::Off {
                (self.send[0][place], self.send[1][place]) = (left[i] * out, right[i] * out);
            } else {
                let click = self.click(back[0] + back[1]);
                (self.send[0][place], self.send[1][place]) = (click, click);
            }
            let wet = if self.test == Test::Off { self.wet.next() } else { 0.0 };
            left[i] = dry[0][i] + (back[0] * home - dry[0][i]) * wet;
            right[i] = dry[1][i] + (back[1] * home - dry[1][i]) * wet;
        }
    }
}
