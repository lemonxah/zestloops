use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zeststepper_model::patch::{PATCH_IN, PATCH_OUT, Part, Patch, Wire};
use zeststepper_model::{Device, Project, SampleId};

#[derive(Serialize, Deserialize)]
pub struct SavedPatch {
    pub patch: Patch,
    #[serde(default)]
    sounds: Vec<(SampleId, PathBuf)>,
}

impl SavedPatch {
    pub fn new(project: &Project, device: &Device) -> Option<Self> {
        let Device::Patch(patch) = device else { return None };
        let sounds = device.samples().filter_map(|id| Some((id, project.sample(id)?.path.clone()))).collect();
        Some(Self { patch: patch.clone(), sounds })
    }

    pub fn put_into(mut self, project: &mut Project) -> Device {
        self.patch.repair();
        let known: Vec<(SampleId, SampleId)> = self.sounds.into_iter().map(|(id, path)| (id, project.add_sample(path))).collect();
        let mut device = Device::Patch(self.patch);
        device.swap_samples(|id| known.iter().find(|k| k.0 == id).map(|k| k.1));
        device
    }
}

struct Maker(Patch);

impl Maker {
    fn part(&mut self, kind: &'static str, preset: &str, at: (f32, f32)) -> u32 {
        let kind = zeststepper_dsp::device(kind).expect("a device of this program");
        let plays = kind.kind == zeststepper_dsp::DeviceType::Instrument;
        let values = zeststepper_dsp::presets(kind.id).iter().find(|p| p.name == preset).map_or(&[][..], |p| p.values);
        let params = values.iter().map(|(id, value)| (id.to_string(), *value)).collect();
        let device = Device::BuiltIn { kind: kind.id.into(), params, sample: None };
        let id = self.0.add(device, plays, at).expect("room in the patch");
        self.0.wires.retain(|w| w.from != id);
        id
    }

    fn wires(&mut self, pairs: &[(u32, u32)]) {
        pairs.iter().for_each(|(from, to)| _ = self.0.connect(Wire { from: *from, to: *to, key: false }));
    }

    fn mix(&mut self, id: u32, change: impl FnOnce(&mut Part)) {
        if let Some(part) = self.0.part_mut(id) {
            change(part);
        }
    }
}

fn wide_keys(m: &mut Maker) {
    let keys = m.part("fm", "Electric piano", (110.0, 20.0));
    let pad = m.part("wavetable", "Moving pad", (110.0, 100.0));
    let chorus = m.part("chorus", "Wide", (290.0, 20.0));
    let hall = m.part("reverb", "Hall", (470.0, 60.0));
    m.mix(pad, |p| p.mix.level = 0.6);
    m.wires(&[(keys, chorus), (chorus, hall), (pad, hall), (hall, PATCH_OUT)]);
}

fn bass_and_lead(m: &mut Maker) {
    let bass = m.part("wavetable", "Talking bass", (110.0, 20.0));
    let lead = m.part("wavetable", "Sync lead", (110.0, 100.0));
    let warm = m.part("distortion", "Warm", (290.0, 20.0));
    let echo = m.part("delay", "Ping-pong", (290.0, 100.0));
    m.mix(bass, |p| p.mix.high = 59.0);
    m.mix(lead, |p| p.mix.low = 60.0);
    m.wires(&[(bass, warm), (warm, PATCH_OUT), (lead, echo), (echo, PATCH_OUT)]);
}

fn stacked_plucks(m: &mut Maker) {
    let string = m.part("pluck", "Steel guitar", (110.0, 20.0));
    let bell = m.part("additive", "Bell", (110.0, 100.0));
    let space = m.part("reverb", "Plate", (290.0, 100.0));
    m.mix(bell, |p| (p.mix.keys, p.mix.level) = (12.0, 0.5));
    m.wires(&[(string, PATCH_OUT), (string, space), (bell, space), (space, PATCH_OUT)]);
}

fn beside(m: &mut Maker) {
    let hard = m.part("compressor", "Punch", (150.0, 100.0));
    m.mix(hard, |p| p.mix.level = 0.7);
    m.wires(&[(PATCH_IN, PATCH_OUT), (PATCH_IN, hard), (hard, PATCH_OUT)]);
}

fn ducked_echo(m: &mut Maker) {
    let echo = m.part("delay", "Quarter echo", (150.0, 100.0));
    let duck = m.part("compressor", "Pump from a key", (330.0, 100.0));
    m.mix(echo, |p| {
        if let Device::BuiltIn { params, .. } = &mut p.device {
            params.insert("mix".into(), 100.0);
        }
    });
    m.wires(&[(PATCH_IN, PATCH_OUT), (PATCH_IN, echo), (echo, duck), (duck, PATCH_OUT)]);
    m.0.connect(Wire { from: PATCH_IN, to: duck, key: true });
}

fn dirt_and_clean(m: &mut Maker) {
    let tone = m.part("eq", "Clear the lows", (150.0, 100.0));
    let dirt = m.part("distortion", "Crunch", (330.0, 100.0));
    let room = m.part("reverb", "Small room", (510.0, 60.0));
    m.mix(dirt, |p| p.mix.level = 0.6);
    m.wires(&[(PATCH_IN, room), (PATCH_IN, tone), (tone, dirt), (dirt, room), (room, PATCH_OUT)]);
}

const KIT: [(&str, u32); 16] = [
    ("Kick", 0),
    ("Rim", 0),
    ("Snare", 0),
    ("Clap", 0),
    ("Crack snare", 0),
    ("Low tom", 0),
    ("Closed hat", 1),
    ("Long kick", 0),
    ("Cowbell", 0),
    ("High tom", 0),
    ("Open hat", 1),
    ("Tight kick", 0),
    ("Low snare", 0),
    ("Cymbal", 0),
    ("Hard kick", 0),
    (HIGH_CYMBAL, 0),
];
const HIGH_CYMBAL: &str = "High cymbal";

fn drum_kit(m: &mut Maker) {
    m.0.pads = true;
    for (i, (name, choke)) in KIT.iter().enumerate() {
        let (preset, shift) = if *name == HIGH_CYMBAL { ("Cymbal", 5.0) } else { (*name, 0.0) };
        let id = m.part("drum", preset, (24.0, 20.0));
        let key = crate::pads::FIRST as f32 + i as f32;
        m.mix(id, |p| {
            p.name = name.to_string();
            (p.mix.low, p.mix.high, p.mix.keys, p.mix.choke) = (key, key, 60.0 - key + shift, *choke as f32);
        });
        m.wires(&[(id, PATCH_OUT)]);
    }
    m.0.tidy();
}

pub fn kit() -> Patch {
    let mut maker = Maker(Patch::instrument());
    drum_kit(&mut maker);
    maker.0
}

type Factory = [(&'static str, fn(&mut Maker))];

const INSTRUMENTS: &Factory =
    &[("Wide keys", wide_keys), ("Bass and lead split", bass_and_lead), ("Stacked strings", stacked_plucks), ("Drum pads", drum_kit)];
const EFFECTS: &Factory =
    &[("Compression beside the sound", beside), ("Echo that makes room", ducked_echo), ("Dirt on the high part", dirt_and_clean)];

fn factory(plays: bool) -> &'static Factory {
    if plays { INSTRUMENTS } else { EFFECTS }
}

pub fn names(plays: bool) -> impl Iterator<Item = &'static str> {
    factory(plays).iter().map(|f| f.0)
}

pub fn ready_made(plays: bool, index: usize) -> Option<Patch> {
    let mut maker = Maker(Patch { plays, pads: false, parts: Vec::new(), wires: Vec::new() });
    factory(plays).get(index)?.1(&mut maker);
    Some(maker.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_made_patches_are_whole() {
        for plays in [true, false] {
            for (index, name) in names(plays).enumerate() {
                let patch = ready_made(plays, index).unwrap();
                let mut fixed = patch.clone();
                fixed.repair();
                assert_eq!(fixed, patch, "{name}");
                let params = |p: &Part| matches!(&p.device, Device::BuiltIn { params, .. } if !params.is_empty());
                assert!(patch.parts.iter().filter(|p| !params(p)).count() <= 1, "{name}");
                for part in &patch.parts {
                    assert!(patch.wires.iter().any(|w| w.from == part.id), "{name}");
                    assert!(part.plays || patch.wires.iter().any(|w| w.to == part.id), "{name}");
                }
            }
            assert!(ready_made(plays, 99).is_none());
        }
    }
}
