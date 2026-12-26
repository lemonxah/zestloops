use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

#[derive(Debug, Default)]
pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }

    pub fn store(&self, value: f32) {
        self.0.store(value.to_bits(), Relaxed);
    }

    pub fn raise(&self, value: f32) {
        if value > self.load() {
            self.store(value);
        }
    }

    pub fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Relaxed))
    }
}

#[derive(Debug, Default)]
pub struct AtomicF64(AtomicU64);

impl AtomicF64 {
    pub fn load(&self) -> f64 {
        f64::from_bits(self.0.load(Relaxed))
    }

    pub fn store(&self, value: f64) {
        self.0.store(value.to_bits(), Relaxed);
    }
}

#[derive(Debug, Default)]
pub struct Meter {
    pub left: AtomicF32,
    pub right: AtomicF32,
}

impl Meter {
    pub fn add(&self, left: &[f32], right: &[f32]) {
        let peak = |data: &[f32]| data.iter().fold(0.0f32, |a, x| a.max(x.abs()));
        self.left.raise(peak(left));
        self.right.raise(peak(right));
    }

    pub fn take(&self) -> (f32, f32) {
        (self.left.take(), self.right.take())
    }
}

#[derive(Debug, Default)]
pub struct Shared {
    pub playing: AtomicBool,
    pub recording: AtomicBool,
    pub tick: AtomicF64,
    pub seconds: AtomicF64,
    pub bpm: AtomicF64,
    pub beats: AtomicU32,
    pub unit: AtomicU32,
    pub load: AtomicF32,
    pub overruns: AtomicU32,
    pub latency: AtomicU32,
    pub voices: AtomicU32,
}

impl Shared {
    pub fn new() -> Arc<Self> {
        let new = Self::default();
        new.bpm.store(120.0);
        new.beats.store(4, Relaxed);
        new.unit.store(4, Relaxed);
        Arc::new(new)
    }

    pub fn is_playing(&self) -> bool {
        self.playing.load(Relaxed)
    }

    pub fn is_recording(&self) -> bool {
        self.recording.load(Relaxed)
    }
}
