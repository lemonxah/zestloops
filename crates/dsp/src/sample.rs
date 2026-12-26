use std::sync::Arc;

use crate::font::Font;
use crate::reader::{Loop, Reader};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sample {
    pub left: Vec<f32>,
    pub right: Option<Vec<f32>>,
    pub rate: f32,
    pub font: Option<Arc<Font>>,
}

fn hermite(data: &[f32], index: usize, x: f32) -> f32 {
    let at = |i: usize| data.get(i).copied().unwrap_or(0.0);
    curved([if index == 0 { 0.0 } else { at(index - 1) }, at(index), at(index + 1), at(index + 2)], x)
}

pub(crate) fn curved([a, b, c, d]: [f32; 4], x: f32) -> f32 {
    let c1 = 0.5 * (c - a);
    let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
    let c3 = 0.5 * (d - a) + 1.5 * (b - c);
    ((c3 * x + c2) * x + c1) * x + b
}

impl Sample {
    pub fn mono(left: Vec<f32>, rate: f32) -> Self {
        Self { left, right: None, rate, font: None }
    }

    pub fn stereo(left: Vec<f32>, right: Vec<f32>, rate: f32) -> Self {
        Self { left, right: Some(right), rate, font: None }
    }

    pub fn font(font: Font) -> Self {
        Self { rate: 48_000.0, font: Some(Arc::new(font)), ..Self::default() }
    }

    pub fn len(&self) -> usize {
        self.left.len()
    }

    pub fn is_empty(&self) -> bool {
        self.left.is_empty()
    }

    pub fn seconds(&self) -> f64 {
        self.len() as f64 / self.rate.max(1.0) as f64
    }

    pub fn at(&self, position: f64) -> (f32, f32) {
        if position < 0.0 {
            return (0.0, 0.0);
        }
        let index = position as usize;
        let x = (position - index as f64) as f32;
        let left = hermite(&self.left, index, x);
        (left, self.right.as_ref().map_or(left, |right| hermite(right, index, x)))
    }

    pub fn heard(&self, position: f64, step: f64, looped: Loop) -> (f32, f32) {
        if position < 0.0 {
            return (0.0, 0.0);
        }
        if step <= 1.0 + 1e-6 && position.fract() == 0.0 {
            let get = |side: &Vec<f32>| side.get(position as usize).copied().unwrap_or(0.0);
            let left = get(&self.left);
            return (left, self.right.as_ref().map_or(left, get));
        }
        let reader = Reader::new(position, step);
        let left = reader.read(&self.left, looped);
        (left, self.right.as_ref().map_or(left, |right| reader.read(right, looped)))
    }

    pub fn peaks(&self, from: usize, to: usize) -> (f32, f32) {
        let to = to.min(self.len());
        let from = from.min(to);
        let step = ((to - from) / 256).max(1);
        let sides = std::iter::once(&self.left).chain(self.right.as_ref());
        sides
            .flat_map(|side| side[from..to].iter().step_by(step))
            .fold((0.0, 0.0), |(low, high), v| (v.min(low), v.max(high)))
    }
}
