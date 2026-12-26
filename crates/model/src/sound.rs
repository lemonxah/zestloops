use serde::{Deserialize, Serialize};

use crate::time::Tick;

pub const BEATS: [u32; 13] = [0, 1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 64, 128];
const PARTS: f64 = 10_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    pub fade_in: Tick,
    pub fade_out: Tick,
    pub pitch: f32,
    pub speed: f32,
    pub beats: u32,
    pub keep_pitch: bool,
    pub reverse: bool,
}

impl Default for Sound {
    fn default() -> Self {
        Self { fade_in: 0, fade_out: 0, pitch: 0.0, speed: 1.0, beats: 0, keep_pitch: true, reverse: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Playback {
    pub time: f64,
    pub pitch: f64,
}

impl Playback {
    pub fn stretch(self) -> Option<u32> {
        let parts = (self.pitch / self.time * PARTS).round();
        (parts != PARTS).then_some(parts as u32)
    }

    pub fn factor(stretch: u32) -> f64 {
        stretch as f64 / PARTS
    }
}

impl Sound {
    pub fn playback(&self, seconds: f64, bpm: f64) -> Playback {
        let shift = 2f64.powf(self.pitch as f64 / 12.0);
        let speed = self.speed.clamp(0.05, 20.0) as f64;
        let time = match (self.beats, self.keep_pitch) {
            (0, true) => speed,
            (0, false) => speed * shift,
            (beats, _) => (seconds * bpm / 60.0 / beats as f64).clamp(0.01, 100.0),
        };
        let pitch = match (self.beats, self.keep_pitch) {
            (_, true) => shift,
            (0, false) => time,
            (_, false) => time * shift,
        };
        Playback { time, pitch }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_and_pitch_are_apart_or_together() {
        let plain = Sound::default().playback(2.0, 120.0);
        assert_eq!((plain, plain.stretch()), (Playback { time: 1.0, pitch: 1.0 }, None));
        let slow = Sound { speed: 0.5, ..Sound::default() };
        assert_eq!(slow.playback(2.0, 120.0).stretch(), Some(20_000));
        let tape = Sound { speed: 0.5, pitch: 12.0, keep_pitch: false, ..Sound::default() };
        assert_eq!((tape.playback(2.0, 120.0).time, tape.playback(2.0, 120.0).stretch()), (1.0, None));
        let up = Sound { pitch: 12.0, ..Sound::default() };
        assert_eq!(up.playback(2.0, 120.0), Playback { time: 1.0, pitch: 2.0 });
    }

    #[test]
    fn a_length_in_beats_follows_the_tempo() {
        let fit = Sound { beats: 4, ..Sound::default() };
        assert_eq!(fit.playback(2.0, 120.0).stretch(), None);
        assert_eq!(fit.playback(2.0, 60.0), Playback { time: 0.5, pitch: 1.0 });
        let tape = Sound { beats: 4, keep_pitch: false, ..Sound::default() };
        assert_eq!(tape.playback(2.0, 60.0), Playback { time: 0.5, pitch: 0.5 });
    }
}
