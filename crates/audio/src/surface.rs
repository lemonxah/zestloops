use std::cmp::Reverse;

use jack::{Client, MidiIn, MidiOut, Port, PortFlags, ProcessScope, RawMidi};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::routes::MIDI;

pub const LONGEST: usize = 60;
const WAITING: usize = 512;
const IN_ONE_BLOCK: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packet {
    length: u8,
    data: [u8; LONGEST],
}

impl Packet {
    pub fn new(bytes: &[u8]) -> Option<Self> {
        let is_whole = bytes.first().is_some_and(|b| *b >= 0x80) && bytes.len() <= LONGEST;
        is_whole.then(|| {
            let mut data = [0; LONGEST];
            data[..bytes.len()].copy_from_slice(bytes);
            Self { length: bytes.len() as u8, data }
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data[..self.length as usize]
    }
}

pub struct Surface {
    heard: Consumer<Packet>,
    wanted: Producer<Packet>,
}

pub struct SurfacePorts {
    input: Port<MidiIn>,
    output: Port<MidiOut>,
    heard: Producer<Packet>,
    wanted: Consumer<Packet>,
}

impl Surface {
    pub fn heard(&mut self) -> Vec<Packet> {
        std::iter::from_fn(|| self.heard.pop().ok()).collect()
    }

    pub fn send(&mut self, packet: Packet) -> bool {
        self.wanted.push(packet).is_ok()
    }
}

impl SurfacePorts {
    pub fn new(client: &Client) -> Result<(Self, Surface, [String; 2]), String> {
        let refused = |_| "the audio server refused the port for controllers".to_string();
        let input = client.register_port("control_in", MidiIn::default()).map_err(refused)?;
        let output = client.register_port("control_out", MidiOut::default()).map_err(refused)?;
        let names = [input.name().map_err(refused)?, output.name().map_err(refused)?];
        let (heard, app_heard) = RingBuffer::new(WAITING);
        let (app_wanted, wanted) = RingBuffer::new(WAITING);
        Ok((Self { input, output, heard, wanted }, Surface { heard: app_heard, wanted: app_wanted }, names))
    }

    pub fn process(&mut self, scope: &ProcessScope) {
        for message in self.input.iter(scope) {
            if let Some(packet) = Packet::new(message.bytes) {
                let _ = self.heard.push(packet);
            }
        }
        let mut writer = self.output.writer(scope);
        for _ in 0..IN_ONE_BLOCK {
            let Ok(packet) = self.wanted.peek() else { return };
            if writer.write(&RawMidi { time: 0, bytes: packet.bytes() }).is_err() {
                return;
            }
            let _ = self.wanted.pop();
        }
    }
}

pub fn controllers(client: &Client) -> Vec<String> {
    let mut ports = client.ports(None, Some(MIDI), PortFlags::IS_OUTPUT | PortFlags::IS_PHYSICAL);
    ports.retain(|p| !p.to_lowercase().replace('-', " ").contains("midi through"));
    ports
}

pub fn way_back(port: &str, inputs: &[String]) -> Option<String> {
    let there = port.replace("capture", "playback");
    if let Some(same) = inputs.iter().find(|p| **p == there) {
        return Some(same.clone());
    }
    let words = |name: &str| -> Vec<String> {
        let plain = name.to_lowercase().replace(['(', ')', '_', ':', '-'], " ");
        plain.split_whitespace().filter(|w| !matches!(*w, "capture" | "playback" | "midi" | "bridge" | "in" | "out")).map(str::to_string).collect()
    };
    let own = words(port);
    let alike = |other: &String| words(other).iter().filter(|w| own.contains(w)).count();
    let best = inputs.iter().rev().max_by_key(|p| (alike(p), Reverse(words(p).len())))?;
    (alike(best) * 2 > own.len()).then(|| best.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controller_is_answered_on_its_own_port() {
        let list = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let inputs = list(&["Midi-Bridge:Keys (playback): Keys MIDI 1", "Midi-Bridge:Grid 8x8 (playback): Grid 8x8 MIDI 1"]);
        let back = way_back("Midi-Bridge:Grid 8x8 (capture): Grid 8x8 MIDI 1", &inputs);
        assert_eq!(back.as_deref(), Some(inputs[1].as_str()));
        let other = list(&["system:midi_playback_1", "Grid 8x8 MIDI 1 In"]);
        assert_eq!(way_back("Grid 8x8 MIDI 1 Out", &other).as_deref(), Some("Grid 8x8 MIDI 1 In"));
        assert_eq!(way_back("Faders:out", &other), None);
        let two = list(&["Grid X LPX DAW In", "Grid X LPX MIDI In"]);
        assert_eq!(way_back("Grid X LPX MIDI Out", &two).as_deref(), Some("Grid X LPX MIDI In"));
        assert_eq!(way_back("Grid X LPX DAW Out", &two).as_deref(), Some("Grid X LPX DAW In"));
    }

    #[test]
    fn only_whole_messages_are_carried() {
        assert_eq!(Packet::new(&[0x90, 60, 100]).unwrap().bytes(), [0x90, 60, 100]);
        assert_eq!(Packet::new(&[0xf0; LONGEST]).unwrap().bytes().len(), LONGEST);
        assert!(Packet::new(&[]).is_none() && Packet::new(&[60, 1]).is_none() && Packet::new(&[0xf0; LONGEST + 1]).is_none());
    }
}
