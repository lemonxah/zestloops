use serde::{Deserialize, Serialize};

use crate::project::{AutomationId, ChannelId, ClipId, ModulatorId, SlotId, TrackId};
use crate::time::Tick;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ParamOwner {
    Project,
    Channel(ChannelId),
    ChannelMix(ChannelId),
    Track(TrackId),
    Slot(SlotId),
    Clip(ClipId),
    Modulator(ModulatorId),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ParamTarget {
    pub owner: ParamOwner,
    pub param: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum Curve {
    #[default]
    Linear,
    Hold,
    Bend(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub tick: Tick,
    pub value: f32,
    #[serde(default)]
    pub curve: Curve,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Automation {
    pub id: AutomationId,
    pub name: String,
    pub color: u32,
    pub target: ParamTarget,
    pub points: Vec<Point>,
}

impl Curve {
    pub fn shape(self, x: f32) -> f32 {
        match self {
            Curve::Linear => x,
            Curve::Hold => 0.0,
            Curve::Bend(amount) => {
                let power = 2f32.powf(amount.clamp(-1.0, 1.0) * 4.0);
                x.powf(power)
            }
        }
    }
}

impl Automation {
    pub fn value_at(&self, tick: f64) -> f32 {
        let next = self.points.partition_point(|p| p.tick as f64 <= tick);
        let Some(before) = next.checked_sub(1).map(|i| self.points[i]) else {
            return self.points.first().map_or(0.0, |p| p.value);
        };
        let Some(after) = self.points.get(next) else {
            return before.value;
        };
        let x = (tick - before.tick as f64) / (after.tick - before.tick) as f64;
        before.value + (after.value - before.value) * before.curve.shape(x as f32)
    }

    pub fn write(&mut self, points: &[(Tick, f32)]) {
        let (Some(first), Some(last)) = (points.first().map(|p| p.0), points.last().map(|p| p.0)) else { return };
        let point = |tick: Tick, value: f32| Point { tick, value, curve: Curve::Linear };
        let before = first.checked_sub(1).filter(|_| !self.points.is_empty());
        let before = before.map(|tick| point(tick, self.value_at(tick as f64)));
        let after = self.points.last().filter(|p| p.tick > last + 1).map(|_| point(last + 1, self.value_at(last as f64 + 1.0)));
        let edge = before.map_or(first, |p| p.tick);
        self.points.retain(|p| p.tick < edge || p.tick > after.map_or(last, |p| p.tick));
        self.points.extend(before);
        self.points.extend(points.iter().map(|(tick, value)| point(*tick, *value)));
        self.points.extend(after);
        self.sort();
    }

    pub fn is_dense(&self, least: f64) -> bool {
        let span = self.length().saturating_sub(self.points.first().map_or(0, |p| p.tick));
        self.points.len() > 2 && span as f64 / ((self.points.len() - 1) as f64) < least
    }

    pub fn sort(&mut self) {
        self.points.sort_by_key(|p| p.tick);
    }

    pub fn length(&self) -> Tick {
        self.points.last().map_or(0, |p| p.tick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn automation(points: Vec<Point>) -> Automation {
        Automation {
            id: AutomationId(1),
            name: "Volume".into(),
            color: 0,
            target: ParamTarget { owner: ParamOwner::Project, param: "tempo".into() },
            points,
        }
    }

    #[test]
    fn values_follow_the_points_and_hold_outside_them() {
        let a = automation(vec![
            Point { tick: 100, value: 0.0, curve: Curve::Linear },
            Point { tick: 200, value: 1.0, curve: Curve::Hold },
            Point { tick: 300, value: 0.5, curve: Curve::Linear },
        ]);
        assert_eq!(a.value_at(0.0), 0.0);
        assert_eq!(a.value_at(150.0), 0.5);
        assert_eq!(a.value_at(250.0), 1.0);
        assert_eq!(a.value_at(300.0), 0.5);
        assert_eq!(a.value_at(9999.0), 0.5);
        assert_eq!(automation(vec![]).value_at(5.0), 0.0);
    }

    #[test]
    fn a_recorded_part_replaces_only_its_own_time() {
        let straight = |points: &[(Tick, f32)]| {
            automation(points.iter().map(|(tick, value)| Point { tick: *tick, value: *value, curve: Curve::Linear }).collect())
        };
        let mut a = straight(&[(0, 0.0), (1000, 1.0)]);
        a.write(&[(400, 0.9), (600, 0.1)]);
        for (tick, value) in [(200.0, 0.2), (399.0, 0.399), (400.0, 0.9), (500.0, 0.5), (600.0, 0.1), (601.0, 0.601), (800.0, 0.8)] {
            assert!((a.value_at(tick) - value).abs() < 2e-3, "{tick}: {}", a.value_at(tick));
        }
        a.write(&[(0, 0.5), (1000, 0.5)]);
        assert_eq!(a.points.len(), 2);
        let mut b = straight(&[]);
        b.write(&[(5, 0.5)]);
        assert_eq!((b.points.len(), b.value_at(0.0)), (1, 0.5));
        b.write(&[]);
        assert_eq!(b.points.len(), 1);
    }

    #[test]
    fn a_bend_keeps_its_ends_and_moves_the_middle() {
        let up = Curve::Bend(0.5);
        let down = Curve::Bend(-0.5);
        assert_eq!((up.shape(0.0), up.shape(1.0)), (0.0, 1.0));
        assert!(up.shape(0.5) < 0.5 && down.shape(0.5) > 0.5);
    }
}
