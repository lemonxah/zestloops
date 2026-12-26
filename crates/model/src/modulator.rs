use serde::{Deserialize, Serialize};

use crate::automation::ParamTarget;
use crate::project::{ChannelId, ModulatorId, TrackId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Wave {
    #[default]
    Sine,
    Triangle,
    Saw,
    Square,
    Steps,
    Drift,
}

impl Wave {
    pub const ALL: [Self; 6] = [Self::Sine, Self::Triangle, Self::Saw, Self::Square, Self::Steps, Self::Drift];

    pub fn name(self) -> &'static str {
        match self {
            Self::Sine => "Sine",
            Self::Triangle => "Triangle",
            Self::Saw => "Saw",
            Self::Square => "Square",
            Self::Steps => "Random steps",
            Self::Drift => "Random drift",
        }
    }

    pub fn at(self, turns: f64, skew: f32) -> f32 {
        let phase = (turns - turns.floor()) as f32;
        let skew = skew.clamp(0.02, 0.98);
        let phase = if phase < skew { phase / skew * 0.5 } else { 0.5 + (phase - skew) / (1.0 - skew) * 0.5 };
        let random = |turn: f64| {
            let x = (turn as i64 as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            let x = (x ^ (x >> 31)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            (x >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
        };
        match self {
            Self::Sine => (phase * std::f32::consts::TAU).sin(),
            Self::Triangle => 1.0 - 4.0 * ((phase + 0.25).fract() - 0.5).abs(),
            Self::Saw => 1.0 - 2.0 * phase,
            Self::Square => if phase < 0.5 { 1.0 } else { -1.0 },
            Self::Steps => random(turns.floor()),
            Self::Drift => {
                let x = phase * phase * (3.0 - 2.0 * phase);
                random(turns.floor()) * (1.0 - x) + random(turns.floor() + 1.0) * x
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NoteValue {
    Velocity,
    Key,
    Pan,
    #[default]
    X,
    Y,
}

impl NoteValue {
    pub const ALL: [Self; 5] = [Self::Velocity, Self::Key, Self::Pan, Self::X, Self::Y];

    pub fn name(self) -> &'static str {
        match self {
            Self::Velocity => "Velocity",
            Self::Key => "Key",
            Self::Pan => "Pan",
            Self::X => "Free control X",
            Self::Y => "Free control Y",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Source {
    Lfo { wave: Wave, quarters: f32, phase: f32, skew: f32 },
    Follow { track: TrackId, attack: f32, release: f32 },
    Note { channel: ChannelId, value: NoteValue, glide: f32 },
}

impl Source {
    pub const LFO: Self = Self::Lfo { wave: Wave::Sine, quarters: 4.0, phase: 0.0, skew: 0.5 };
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Modulator {
    pub id: ModulatorId,
    pub target: ParamTarget,
    pub source: Source,
    pub depth: f32,
    #[serde(default = "yes")]
    pub on: bool,
}

fn yes() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_stay_in_range_and_repeat() {
        for wave in Wave::ALL {
            let values: Vec<f32> = (0..400).map(|i| wave.at(i as f64 / 100.0, 0.5)).collect();
            assert!(values.iter().all(|v| (-1.0..=1.0).contains(v)), "{wave:?}");
            assert!(values.iter().fold(-1.0f32, |a, b| a.max(*b)) > 0.0, "{wave:?}");
            assert_eq!(wave.at(2.25, 0.5), wave.at(2.25, 0.5));
        }
        assert!((Wave::Sine.at(7.25, 0.5) - 1.0).abs() < 1e-5);
        assert!((Wave::Triangle.at(0.25, 0.5) - 1.0).abs() < 1e-5);
        assert_ne!(Wave::Steps.at(0.5, 0.5), Wave::Steps.at(1.5, 0.5));
    }
}
