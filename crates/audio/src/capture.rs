use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use rtrb::{Consumer, Producer, RingBuffer};

const SECONDS: usize = 10;

#[derive(Default)]
struct State {
    armed: AtomicBool,
    dropped: AtomicBool,
    start: AtomicU64,
}

pub struct Capture {
    state: Arc<State>,
    data: Consumer<[f32; 2]>,
    rate: f32,
}

pub struct CaptureInput {
    state: Arc<State>,
    data: Producer<[f32; 2]>,
    running: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Recording {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub rate: f32,
    pub start_quarter: f64,
    pub has_gaps: bool,
}

pub fn channel(rate: f32) -> (CaptureInput, Capture) {
    let (producer, data) = RingBuffer::new(rate as usize * SECONDS);
    let state = Arc::new(State::default());
    (CaptureInput { state: state.clone(), data: producer, running: false }, Capture { state, data, rate })
}

impl CaptureInput {
    pub fn write(&mut self, left: &[f32], right: &[f32], rolling: bool, quarter: f64) {
        if !rolling || !self.state.armed.load(Relaxed) {
            self.running = false;
            return;
        }
        if !self.running {
            self.running = true;
            self.state.start.store(quarter.to_bits(), Relaxed);
        }
        for (l, r) in left.iter().zip(right) {
            if self.data.push([*l, *r]).is_err() {
                self.state.dropped.store(true, Relaxed);
                break;
            }
        }
    }
}

impl Recording {
    pub fn remove_delay(&mut self, frames: usize) {
        let frames = frames.min(self.left.len());
        self.left.drain(..frames);
        self.right.drain(..frames);
    }
}

impl Capture {
    pub fn arm(&mut self, on: bool) {
        if on {
            while self.data.pop().is_ok() {}
            self.state.dropped.store(false, Relaxed);
        }
        self.state.armed.store(on, Relaxed);
    }

    pub fn is_armed(&self) -> bool {
        self.state.armed.load(Relaxed)
    }

    pub fn read(&mut self, recording: &mut Recording) {
        while let Ok([l, r]) = self.data.pop() {
            recording.left.push(l);
            recording.right.push(r);
        }
        recording.rate = self.rate;
        recording.start_quarter = f64::from_bits(self.state.start.load(Relaxed));
        recording.has_gaps |= self.state.dropped.load(Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_played_while_armed_is_kept() {
        let (mut input, mut capture) = channel(100.0);
        input.write(&[1.0; 10], &[1.0; 10], true, 0.0);
        capture.arm(true);
        input.write(&[2.0; 10], &[2.0; 10], false, 0.0);
        input.write(&[0.5; 10], &[0.25; 10], true, 4.0);
        input.write(&[0.5; 10], &[0.25; 10], true, 4.5);
        let mut recording = Recording::default();
        capture.read(&mut recording);
        assert_eq!((recording.left.len(), recording.right[3], recording.start_quarter), (20, 0.25, 4.0));
        assert!(!recording.has_gaps);
        recording.remove_delay(5);
        assert_eq!((recording.left.len(), recording.right.len(), recording.start_quarter), (15, 15, 4.0));
        input.write(&[0.0; 2000], &[0.0; 2000], true, 5.0);
        capture.read(&mut recording);
        assert!(recording.has_gaps);
    }
}
