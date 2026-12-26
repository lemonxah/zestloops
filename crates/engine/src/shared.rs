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
    pub waiting: AtomicBool,
    pub counting: AtomicBool,
    pub tick: AtomicF64,
    pub seconds: AtomicF64,
    pub bpm: AtomicF64,
    pub beats: AtomicU32,
    pub unit: AtomicU32,
    pub load: AtomicF32,
    pub overruns: AtomicU32,
    pub latency: AtomicU32,
    pub voices: AtomicU32,
    pub midi: AtomicU32,
    pub keys: [AtomicU64; 2],
}

impl Shared {
    pub fn new() -> Arc<Self> {
        let new = Self::default();
        new.bpm.store(120.0);
        new.beats.store(4, Relaxed);
        new.unit.store(4, Relaxed);
        Arc::new(new)
    }

    pub fn press(&self, key: u8, on: bool) {
        let (keys, bit) = (&self.keys[key as usize >> 6 & 1], 1u64 << (key & 63));
        if on { keys.fetch_or(bit, Relaxed) } else { keys.fetch_and(!bit, Relaxed) };
    }

    pub fn pressed_keys(&self) -> u128 {
        let [low, high] = &self.keys;
        low.load(Relaxed) as u128 | (high.load(Relaxed) as u128) << 64
    }

    pub fn is_playing(&self) -> bool {
        self.playing.load(Relaxed)
    }

    pub fn is_recording(&self) -> bool {
        self.recording.load(Relaxed)
    }
}
