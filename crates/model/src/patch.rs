use serde::{Deserialize, Serialize};

use crate::{Device, SampleId};

pub const PATCH_IN: u32 = 0;
pub const PATCH_OUT: u32 = 1;
pub const MAX_PARTS: usize = 64;
pub const CHOKES: f32 = 8.0;
const APART: f32 = 180.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PartMix {
    pub on: bool,
    pub level: f32,
    pub pan: f32,
    pub mix: f32,
    pub keys: f32,
    pub low: f32,
    pub high: f32,
    pub soft: f32,
    pub loud: f32,
    pub choke: f32,
}

impl Default for PartMix {
    fn default() -> Self {
        Self { on: true, level: 1.0, pan: 0.0, mix: 1.0, keys: 0.0, low: 0.0, high: 127.0, soft: 0.0, loud: 127.0, choke: 0.0 }
    }
}

impl PartMix {
    pub const NAMES: [&str; 10] = ["@on", "@level", "@pan", "@mix", "@keys", "@low", "@high", "@soft", "@loud", "@choke"];

    pub fn value(&self, index: usize) -> f32 {
        let on = self.on as u8 as f32;
        let all = [on, self.level, self.pan, self.mix, self.keys, self.low, self.high, self.soft, self.loud, self.choke];
        all.get(index).copied().unwrap_or(0.0)
    }

    pub fn set(&mut self, index: usize, value: f32) {
        match index {
            0 => self.on = value >= 0.5,
            1 => self.level = value.clamp(0.0, 1.25),
            2 => self.pan = value.clamp(-1.0, 1.0),
            3 => self.mix = value.clamp(0.0, 1.0),
            4 => self.keys = value.clamp(-48.0, 48.0),
            5 => self.low = value.clamp(0.0, 127.0),
            6 => self.high = value.clamp(0.0, 127.0),
            7 => self.soft = value.clamp(0.0, 127.0),
            8 => self.loud = value.clamp(0.0, 127.0),
            9 => self.choke = value.clamp(0.0, CHOKES),
            _ => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub id: u32,
    pub device: Device,
    pub at: (f32, f32),
    pub plays: bool,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mix: PartMix,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Wire {
    pub from: u32,
    pub to: u32,
    #[serde(default)]
    pub key: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub plays: bool,
    #[serde(default)]
    pub pads: bool,
    pub parts: Vec<Part>,
    pub wires: Vec<Wire>,
}

impl Patch {
    pub fn instrument() -> Self {
        Self { plays: true, pads: false, parts: Vec::new(), wires: Vec::new() }
    }

    pub fn effect() -> Self {
        let wire = Wire { from: PATCH_IN, to: PATCH_OUT, key: false };
        Self { plays: false, pads: false, parts: Vec::new(), wires: vec![wire] }
    }

    pub fn position(&self, id: u32) -> Option<usize> {
        self.parts.iter().position(|p| p.id == id)
    }

    pub fn part(&self, id: u32) -> Option<&Part> {
        self.parts.iter().find(|p| p.id == id)
    }

    pub fn part_mut(&mut self, id: u32) -> Option<&mut Part> {
        self.parts.iter_mut().find(|p| p.id == id)
    }

    pub fn add(&mut self, device: Device, plays: bool, at: (f32, f32)) -> Option<u32> {
        if self.parts.len() >= MAX_PARTS || plays && !self.plays || matches!(device, Device::Patch(_)) {
            return None;
        }
        let id = self.parts.iter().map(|p| p.id).max().unwrap_or(PATCH_OUT) + 1;
        self.parts.push(Part { id, device, at, plays, name: String::new(), mix: PartMix::default() });
        if plays {
            self.wires.push(Wire { from: id, to: PATCH_OUT, key: false });
        }
        Some(id)
    }

    pub fn insert(&mut self, id: u32, wire: Wire) {
        if self.part(id).is_none_or(|p| p.plays) || !self.wires.contains(&wire) || wire.from == id || wire.to == id {
            return;
        }
        self.wires.retain(|w| *w != wire);
        self.connect(Wire { to: id, key: false, ..wire });
        self.connect(Wire { from: id, ..wire });
    }

    pub fn remove(&mut self, id: u32) {
        let joined = |wire: &&Wire| !wire.key;
        let before: Vec<u32> = self.wires.iter().filter(joined).filter(|w| w.to == id).map(|w| w.from).collect();
        let after: Vec<Wire> = self.wires.iter().filter(|w| w.from == id).copied().collect();
        self.parts.retain(|p| p.id != id);
        self.wires.retain(|w| w.from != id && w.to != id);
        for from in before {
            after.iter().for_each(|w| _ = self.connect(Wire { from, ..*w }));
        }
    }

    pub fn copy(&mut self, id: u32) -> Option<u32> {
        let part = self.part(id)?.clone();
        let new = self.add(part.device, part.plays, (part.at.0 + 16.0, part.at.1 + 60.0))?;
        let copy = self.part_mut(new)?;
        (copy.mix, copy.name) = (part.mix, part.name);
        self.wires.retain(|w| w.from != new);
        let wires: Vec<Wire> = self.wires.iter().filter(|w| w.from == id || w.to == id).copied().collect();
        for wire in wires {
            self.connect(if wire.from == id { Wire { from: new, ..wire } } else { Wire { to: new, ..wire } });
        }
        Some(new)
    }

    pub fn make_room(&mut self) {
        for index in self.order() {
            let id = self.parts[index].id;
            let from = self.wires.iter().filter(|w| w.to == id).filter_map(|w| self.part(w.from));
            let left = from.map(|p| p.at.0 + APART).fold(f32::MIN, f32::max);
            let part = &mut self.parts[index];
            part.at.0 = part.at.0.max(left);
        }
    }

    pub fn tidy(&mut self) {
        let mut depths = vec![0usize; self.parts.len()];
        for index in self.order() {
            let id = self.parts[index].id;
            let from = self.wires.iter().filter(|w| w.to == id).filter_map(|w| self.position(w.from));
            depths[index] = from.map(|i| depths[i] + 1).max().unwrap_or(0);
        }
        let mut rows = vec![0usize; self.parts.len() + 1];
        let left = if self.plays { 24.0 } else { 110.0 };
        for (part, depth) in self.parts.iter_mut().zip(depths) {
            part.at = (left + depth as f32 * APART, 20.0 + rows[depth] as f32 * 64.0);
            rows[depth] += 1;
        }
    }

    fn reaches(&self, from: u32, to: u32) -> bool {
        from == to || self.wires.iter().filter(|w| w.from == from && w.to != from).any(|w| self.reaches(w.to, to))
    }

    pub fn can_connect(&self, wire: Wire) -> bool {
        let starts = if wire.from == PATCH_IN { !self.plays } else { self.part(wire.from).is_some() };
        let ends = wire.to == PATCH_OUT && !wire.key || self.part(wire.to).is_some_and(|p| !p.plays);
        starts && ends && !self.wires.contains(&wire) && !self.reaches(wire.to, wire.from)
    }

    pub fn connect(&mut self, wire: Wire) -> bool {
        let can = self.can_connect(wire);
        if can {
            self.wires.push(wire);
        }
        can
    }

    pub fn order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = Vec::with_capacity(self.parts.len());
        while order.len() < self.parts.len() {
            let waits = |id: u32| {
                let open = |w: &Wire| self.position(w.from).is_some_and(|from| !order.contains(&from));
                self.wires.iter().any(|w| w.to == id && open(w))
            };
            let next = (0..self.parts.len()).find(|i| !order.contains(i) && !waits(self.parts[*i].id));
            match next {
                Some(next) => order.push(next),
                None => break,
            }
        }
        order
    }

    pub fn repair(&mut self) {
        let plays = self.plays;
        self.pads &= plays;
        let mut known = Vec::new();
        self.parts.retain(|p| {
            let good = p.id > PATCH_OUT && !known.contains(&p.id) && !matches!(p.device, Device::Patch(_)) && (plays || !p.plays);
            known.push(p.id);
            good
        });
        self.parts.truncate(MAX_PARTS);
        for wire in std::mem::take(&mut self.wires) {
            self.connect(wire);
        }
        for part in &mut self.parts {
            let mix = part.mix;
            (0..PartMix::NAMES.len()).for_each(|i| part.mix.set(i, mix.value(i)));
        }
    }
}

pub fn part_param(part: u32, param: &str) -> String {
    format!("{part}:{param}")
}

pub fn split_param(param: &str) -> Option<(u32, &str)> {
    let (part, param) = param.split_once(':')?;
    Some((part.parse().ok()?, param))
}

impl Device {
    pub fn all(&self) -> impl Iterator<Item = &Device> {
        let parts = match self {
            Self::Patch(patch) => patch.parts.as_slice(),
            _ => &[],
        };
        std::iter::once(self).chain(parts.iter().map(|p| &p.device))
    }

    pub fn each_mut(&mut self, change: &mut impl FnMut(&mut Device)) {
        if let Self::Patch(patch) = self {
            patch.parts.iter_mut().for_each(|p| change(&mut p.device));
        } else {
            change(self);
        }
    }

    pub fn samples(&self) -> impl Iterator<Item = SampleId> {
        self.all().filter_map(|device| match device {
            Self::BuiltIn { sample, .. } => *sample,
            _ => None,
        })
    }

    pub fn swap_samples(&mut self, new: impl Fn(SampleId) -> Option<SampleId>) {
        self.each_mut(&mut |device| {
            if let Self::BuiltIn { sample, .. } = device {
                *sample = sample.and_then(&new);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire(from: u32, to: u32) -> Wire {
        Wire { from, to, key: false }
    }

    #[test]
    fn wires_never_make_a_circle() {
        let mut patch = Patch::effect();
        let a = patch.add(Device::built_in("eq"), false, (0.0, 0.0)).unwrap();
        let b = patch.add(Device::built_in("delay"), false, (0.0, 0.0)).unwrap();
        assert!(patch.connect(wire(PATCH_IN, b)) && patch.connect(wire(b, a)) && patch.connect(wire(a, PATCH_OUT)));
        assert!(!patch.connect(wire(a, b)) && !patch.connect(wire(a, a)) && !patch.connect(wire(b, a)));
        assert!(!patch.connect(wire(PATCH_OUT, a)) && !patch.connect(wire(a, PATCH_IN)));
        assert_eq!(patch.order(), [1, 0]);
        patch.tidy();
        assert!(patch.parts[0].at.0 > patch.parts[1].at.0);
        let twin = patch.copy(b).unwrap();
        assert!(patch.wires.contains(&wire(PATCH_IN, twin)) && patch.wires.contains(&wire(twin, a)));
        patch.remove(twin);
        patch.remove(b);
        assert_eq!(patch.wires, [wire(PATCH_IN, PATCH_OUT), wire(a, PATCH_OUT), wire(PATCH_IN, a)]);
    }

    #[test]
    fn a_part_is_put_into_a_wire() {
        let mut patch = Patch::instrument();
        let synth = patch.add(Device::built_in("synth"), true, (0.0, 0.0)).unwrap();
        let reverb = patch.add(Device::built_in("reverb"), false, (0.0, 0.0)).unwrap();
        patch.insert(reverb, wire(synth, PATCH_OUT));
        patch.make_room();
        assert_eq!(patch.parts[1].at, (180.0, 0.0));
        assert_eq!(patch.wires, [wire(synth, reverb), wire(reverb, PATCH_OUT)]);
        assert!(!patch.can_connect(wire(PATCH_IN, reverb)) && !patch.can_connect(wire(reverb, synth)));
        assert!(patch.add(Device::Patch(Patch::effect()), false, (0.0, 0.0)).is_none());
        assert!(Patch::effect().add(Device::built_in("synth"), true, (0.0, 0.0)).is_none());
    }

    #[test]
    fn a_broken_patch_is_repaired() {
        let mut patch = Patch::effect();
        let a = patch.add(Device::built_in("eq"), false, (0.0, 0.0)).unwrap();
        let mut twin = patch.parts[0].clone();
        twin.mix.level = 90.0;
        patch.parts.push(twin.clone());
        patch.parts.push(Part { id: 9, ..twin });
        patch.wires = vec![wire(a, 9), wire(9, a), wire(5, a), wire(a, a), wire(a, 9)];
        patch.repair();
        assert_eq!((patch.parts.len(), patch.wires.len()), (2, 1));
        assert_eq!(patch.parts[1].mix.level, 1.25);
        assert_eq!(patch.order(), [0, 1]);
    }

    #[test]
    fn names_of_parameters_hold_the_part() {
        assert_eq!(split_param(&part_param(3, "cutoff")), Some((3, "cutoff")));
        assert_eq!(split_param("cutoff"), None);
        assert_eq!(split_param("send:3"), None);
    }
}
