use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use jack::{AudioIn, AudioOut, Client, Port, PortFlags, ProcessScope};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::capture::{self, Capture, CaptureInput};
use crate::device::Source;
use crate::routes::{self, Group};

pub const MOST: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackPort {
    pub track: u64,
    pub name: String,
    pub is_input: bool,
    pub other: Option<End>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct End {
    pub name: String,
    pub left: usize,
    pub right: usize,
}

enum Pair {
    Input([Port<AudioIn>; 2], Box<CaptureInput>, Arc<AtomicBool>),
    Output([Port<AudioOut>; 2]),
}

struct Wire {
    track: u64,
    pair: Pair,
}

enum Change {
    Add(Wire),
    Remove(u64, bool),
}

pub struct Playing {
    wires: Vec<Wire>,
    changes: Consumer<Change>,
    old: Producer<Wire>,
}

pub struct Ports {
    known: Vec<TrackPort>,
    changes: Producer<Change>,
    old: Consumer<Wire>,
    captures: HashMap<u64, Capture>,
    links: HashMap<(u64, bool), [String; 2]>,
    fed: HashMap<u64, Arc<AtomicBool>>,
}

pub fn channel() -> (Playing, Ports) {
    let (change_tx, changes) = RingBuffer::new(MOST * 4);
    let (old_tx, old) = RingBuffer::new(MOST * 4);
    let playing = Playing { wires: Vec::with_capacity(MOST), changes, old: old_tx };
    (playing, Ports { known: Vec::new(), changes: change_tx, old, captures: HashMap::new(), links: HashMap::new(), fed: HashMap::new() })
}

impl Wire {
    fn is(&self, track: u64, is_input: bool) -> bool {
        self.track == track && matches!(self.pair, Pair::Input(..)) == is_input
    }
}

impl Playing {
    pub fn follow(&mut self) {
        while self.old.slots() > 0 {
            match self.changes.pop() {
                Ok(Change::Add(wire)) if self.wires.len() < MOST => self.wires.push(wire),
                Ok(Change::Add(wire)) => {
                    let _ = self.old.push(wire);
                }
                Ok(Change::Remove(track, is_input)) => {
                    if let Some(at) = self.wires.iter().position(|w| w.is(track, is_input)) {
                        let _ = self.old.push(self.wires.swap_remove(at));
                    }
                }
                Err(_) => break,
            }
        }
    }

    pub fn read(&mut self, source: &mut impl Source, scope: &ProcessScope, rolling: bool, quarter: f64) {
        for wire in &mut self.wires {
            if let Pair::Input([left, right], capture, is_fed) = &mut wire.pair {
                let (left, right) = (left.as_slice(scope), right.as_slice(scope));
                capture.write(left, right, rolling, quarter);
                source.track_input(wire.track, left, right, is_fed.load(Relaxed));
            }
        }
    }

    pub fn write(&mut self, source: &mut impl Source, scope: &ProcessScope) {
        for wire in &mut self.wires {
            if let Pair::Output([left, right]) = &mut wire.pair {
                source.track_output(wire.track, left.as_mut_slice(scope), right.as_mut_slice(scope));
            }
        }
    }
}

pub fn port_names(wanted: &TrackPort, others: &[TrackPort]) -> [String; 2] {
    let clean = |name: &str| name.replace(':', " ").trim().chars().take(60).collect::<String>();
    let base = clean(&wanted.name);
    let same = |p: &&TrackPort| p.is_input == wanted.is_input && clean(&p.name) == base;
    let before = others.iter().filter(same).take_while(|p| p.track != wanted.track).count();
    let number = if before == 0 { String::new() } else { format!(" {}", before + 1) };
    let kind = if wanted.is_input { "in" } else { "out" };
    ["l", "r"].map(|side| format!("{base}{number} {kind}_{side}"))
}

impl Ports {
    pub fn follow(&mut self, client: &Client, wanted: &[TrackPort]) {
        while let Ok(wire) = self.old.pop() {
            let result = match wire.pair {
                Pair::Input([a, b], ..) => client.unregister_port(a).and(client.unregister_port(b)),
                Pair::Output([a, b]) => client.unregister_port(a).and(client.unregister_port(b)),
            };
            if let Err(e) = result {
                log::warn!("A port could not be removed: {e}");
            }
        }
        let wanted = &wanted[..wanted.len().min(MOST)];
        if self.known != wanted {
            self.change(client, wanted);
        }
        self.link(client);
        self.notice_connections(client);
    }

    pub fn capture(&mut self, track: u64) -> Option<&mut Capture> {
        self.captures.get_mut(&track)
    }

    pub fn input_name(&self, client: &Client, track: u64) -> Option<String> {
        let port = self.known.iter().find(|p| p.is_input && p.track == track)?;
        Some(format!("{}:{}", client.name(), port_names(port, &self.known)[0]))
    }

    pub fn links(&self, client: &Client) -> Vec<(String, String)> {
        let of = |port: &TrackPort| {
            let ours = self.full_names(client, port);
            let theirs = self.links.get(&(port.track, port.is_input)).into_iter().flatten().cloned();
            theirs.zip(ours).map(|(theirs, ours)| wire(port.is_input, theirs, ours)).collect::<Vec<_>>()
        };
        self.known.iter().flat_map(of).collect()
    }

    fn full_names(&self, client: &Client, port: &TrackPort) -> [String; 2] {
        port_names(port, &self.known).map(|name| format!("{}:{name}", client.name()))
    }

    fn link(&mut self, client: &Client) {
        let is_used = self.known.iter().any(|p| p.other.is_some());
        if !is_used && self.links.is_empty() {
            return;
        }
        let (sources, sinks) = (routes::sources(client), routes::sinks(client));
        for port in &self.known {
            let key = (port.track, port.is_input);
            let ours = self.full_names(client, port);
            let theirs = port.other.as_ref().and_then(|end| ports_of(if port.is_input { &sources } else { &sinks }, end));
            if self.links.get(&key) == theirs.as_ref() {
                continue;
            }
            for (theirs, ours) in self.links.remove(&key).into_iter().flatten().zip(ours.clone()) {
                let (from, to) = wire(port.is_input, theirs, ours);
                let _ = client.disconnect_ports_by_name(&from, &to);
            }
            for (theirs, ours) in theirs.clone().into_iter().flatten().zip(ours) {
                let (from, to) = wire(port.is_input, theirs, ours);
                if let Err(e) = client.connect_ports_by_name(&from, &to) {
                    log::warn!("Could not connect {from} to {to}: {e}");
                }
            }
            if let Some(theirs) = theirs {
                self.links.insert(key, theirs);
            }
        }
        self.links.retain(|key, _| self.known.iter().any(|p| (p.track, p.is_input) == *key));
    }

    fn notice_connections(&self, client: &Client) {
        for port in self.known.iter().filter(|p| p.is_input) {
            let is_connected = |name: String| {
                let count = client.port_by_name(&name).and_then(|p| p.connected_count().ok());
                count.is_some_and(|count| count > 0)
            };
            if let Some(fed) = self.fed.get(&port.track) {
                fed.store(self.full_names(client, port).into_iter().any(is_connected), Relaxed);
            }
        }
    }

    fn change(&mut self, client: &Client, wanted: &[TrackPort]) {
        let same = |a: &TrackPort, b: &TrackPort| (a.track, a.is_input) == (b.track, b.is_input);
        for gone in self.known.iter().filter(|k| !wanted.iter().any(|w| same(k, w))) {
            let _ = self.changes.push(Change::Remove(gone.track, gone.is_input));
            if gone.is_input {
                self.captures.remove(&gone.track);
                self.fed.remove(&gone.track);
            }
        }
        let mut known = Vec::new();
        for port in wanted {
            let names = port_names(port, wanted);
            match self.known.iter().find(|k| same(k, port)) {
                Some(old) => rename(client, &port_names(old, &self.known), &names),
                None => match register(client, port, &names) {
                    Ok((wire, capture)) => {
                        if let Pair::Input(_, _, fed) = &wire.pair {
                            self.fed.insert(port.track, fed.clone());
                        }
                        let _ = self.changes.push(Change::Add(wire));
                        self.captures.extend(capture.map(|c| (port.track, c)));
                    }
                    Err(e) => {
                        log::warn!("The ports of {} could not be made: {e}", port.name);
                        continue;
                    }
                },
            }
            known.push(port.clone());
        }
        self.known = known;
    }
}

fn register(client: &Client, port: &TrackPort, names: &[String; 2]) -> Result<(Wire, Option<Capture>), jack::Error> {
    let [a, b] = names;
    let (pair, capture) = match port.is_input {
        true => {
            let ports = [client.register_port(a, AudioIn::default())?, client.register_port(b, AudioIn::default())?];
            let (input, capture) = capture::channel(client.sample_rate() as f32);
            (Pair::Input(ports, Box::new(input), Arc::default()), Some(capture))
        }
        false => {
            let ports = [client.register_port(a, AudioOut::default())?, client.register_port(b, AudioOut::default())?];
            (Pair::Output(ports), None)
        }
    };
    Ok((Wire { track: port.track, pair }, capture))
}

fn wire(is_input: bool, theirs: String, ours: String) -> (String, String) {
    if is_input { (theirs, ours) } else { (ours, theirs) }
}

pub fn ports_of(groups: &[Group], end: &End) -> Option<[String; 2]> {
    let group = groups.iter().find(|g| g.name == end.name)?;
    let left = group.ports.get(end.left)?;
    Some([left.clone(), group.ports.get(end.right).unwrap_or(left).clone()])
}

fn rename(client: &Client, old: &[String; 2], new: &[String; 2]) {
    for (old, new) in old.iter().zip(new).filter(|(old, new)| old != new) {
        let full = client.ports(None, None, PortFlags::empty()).into_iter().find(|p| *p == format!("{}:{old}", client.name()));
        let port = full.and_then(|name| client.port_by_name(&name));
        if let Some(Err(e)) = port.map(|mut port| port.set_name(new)) {
            log::warn!("The port {old} could not be renamed: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_with_the_same_name_get_ports_with_different_names() {
        let port = |track, name: &str, is_input| TrackPort { track, name: name.into(), is_input, other: None };
        let all = [port(1, "Bass", false), port(2, "Bass", false), port(3, "Bass", true), port(4, "FX: 1", false)];
        let names = |i: usize| port_names(&all[i], &all);
        assert_eq!(names(0), ["Bass out_l", "Bass out_r"]);
        assert_eq!(names(1), ["Bass 2 out_l", "Bass 2 out_r"]);
        assert_eq!(names(2), ["Bass in_l", "Bass in_r"]);
        assert_eq!(names(3)[0], "FX  1 out_l");
    }

    #[test]
    fn one_channel_or_a_pair_of_a_card_is_found() {
        let ports = (1..=4).map(|i| format!("Card:capture_{i}")).collect();
        let sources = [Group { name: "Card".into(), ports }];
        let of = |name: &str, left, right| ports_of(&sources, &End { name: name.into(), left, right });
        assert_eq!(of("Card", 2, 3), Some(["Card:capture_3".into(), "Card:capture_4".into()]));
        assert_eq!(of("Card", 1, 1), Some(["Card:capture_2".into(), "Card:capture_2".into()]));
        assert_eq!(of("Card", 0, 9), Some(["Card:capture_1".into(), "Card:capture_1".into()]));
        assert_eq!((of("Card", 7, 7), of("Gone", 0, 1)), (None, None));
    }
}
