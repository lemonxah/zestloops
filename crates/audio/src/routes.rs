use std::collections::HashSet;

use jack::{Client, LatencyType, PortFlags};
use serde::{Deserialize, Serialize};

use crate::surface::{controllers, way_back};

const AUDIO: &str = "32 bit float mono audio";
pub(crate) const MIDI: &str = "8 bit raw midi";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Route {
    #[default]
    System,
    Manual,
    Named(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Routes {
    pub output: Route,
    pub input: Route,
    pub capture: bool,
    pub midi: bool,
    pub controller: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub ports: Vec<String>,
}

pub fn group(ports: &[String], physical: &[String], prefix: &str) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for port in ports {
        let Some((name, short)) = port.rsplit_once(':') else { continue };
        if !short.starts_with(prefix) && !physical.contains(port) {
            continue;
        }
        match groups.iter_mut().find(|g| g.name == name) {
            Some(group) => group.ports.push(port.clone()),
            None => groups.push(Group { name: name.into(), ports: vec![port.clone()] }),
        }
    }
    groups
}

pub fn pick<'a>(groups: &'a [Group], route: &Route) -> Option<&'a Group> {
    match route {
        Route::System => groups.first(),
        Route::Manual => None,
        Route::Named(name) => groups.iter().find(|g| g.name == *name),
    }
}

pub fn pairs(ours: &[String; 2], theirs: &[String]) -> Vec<(String, String)> {
    let Some(first) = theirs.first() else { return Vec::new() };
    let second = theirs.get(1).unwrap_or(first);
    vec![(ours[0].clone(), first.clone()), (ours[1].clone(), second.clone())]
}

fn devices(client: &Client, flag: PortFlags, prefix: &str) -> Vec<Group> {
    let ports = client.ports(None, Some(AUDIO), flag);
    let physical = client.ports(None, Some(AUDIO), flag | PortFlags::IS_PHYSICAL);
    group(&ports, &physical, prefix)
}

pub fn outputs(client: &Client) -> Vec<Group> {
    devices(client, PortFlags::IS_INPUT, "playback")
}

pub fn inputs(client: &Client) -> Vec<Group> {
    devices(client, PortFlags::IS_OUTPUT, "capture")
}

pub fn sources(client: &Client) -> Vec<Group> {
    let own = client.name();
    let mut list = inputs(client);
    let all = client.ports(None, Some(AUDIO), PortFlags::IS_OUTPUT);
    let others = group(&all, &all, "").into_iter().filter(|g| g.name != own);
    let others: Vec<Group> = others.filter(|g| !list.iter().any(|k| k.name == g.name)).collect();
    list.extend(others);
    list
}

pub fn sinks(client: &Client) -> Vec<Group> {
    let own = client.name();
    let mut list = outputs(client);
    let all = client.ports(None, Some(AUDIO), PortFlags::IS_INPUT);
    let others = group(&all, &all, "").into_iter().filter(|g| g.name != own);
    let others: Vec<Group> = others.filter(|g| !list.iter().any(|k| k.name == g.name)).collect();
    list.extend(others);
    list
}

pub fn device_name(port: &str) -> String {
    let (client, rest) = port.split_once(':').unwrap_or((port, ""));
    if !matches!(client, "Midi-Bridge" | "a2j" | "system") {
        return client.trim().into();
    }
    let name = rest.split(": ").next().unwrap_or(rest).trim();
    let name = name.trim_end_matches("(capture)").trim_end();
    let numbered = name.rsplit_once(" [").filter(|(_, number)| number.trim_end_matches(']').bytes().all(|b| b.is_ascii_digit()));
    numbered.map_or(name, |(name, _)| name).trim().into()
}

pub fn round_trip(client: &Client, input: &str, output: &str) -> usize {
    let latency = |name: &str, kind| {
        let range = client.port_by_name(name).and_then(|p| p.get_latency_range(kind).ok());
        range.map_or(0, |r| r.1 as usize)
    };
    let (input, output) = (latency(input, LatencyType::Capture), latency(output, LatencyType::Playback));
    log::info!("Latency: {input} frames in, {output} frames out");
    if input + output > 0 { input + output } else { client.buffer_size() as usize }
}

pub fn is_linked(client: &Client, (from, to): &(String, String)) -> bool {
    let known = client.port_by_name(from).filter(|_| client.port_by_name(to).is_some());
    known.is_none_or(|port| port.is_connected_to(to).unwrap_or(true))
}

#[derive(Default)]
struct Wire {
    target: Option<Group>,
    links: Vec<(String, String)>,
}

impl Wire {
    fn follow(&mut self, client: &Client, target: Option<&Group>, links: Vec<(String, String)>) {
        if self.target.as_ref() == target {
            return;
        }
        for (from, to) in self.links.drain(..) {
            let _ = client.disconnect_ports_by_name(&from, &to);
        }
        self.links = links;
        for (from, to) in &self.links {
            if let Err(e) = client.connect_ports_by_name(from, to) {
                log::warn!("Could not connect {from} to {to}: {e}");
            }
        }
        self.target = target.cloned();
    }
}

pub struct Wiring {
    outputs: [String; 2],
    inputs: [String; 2],
    midi: String,
    control: [String; 2],
    output: Wire,
    input: Wire,
    keyboards: HashSet<String>,
    controller: Wire,
}

impl Wiring {
    pub fn new(outputs: [String; 2], inputs: [String; 2], midi: String, control: [String; 2]) -> Self {
        let (output, input, controller) = Default::default();
        Self { outputs, inputs, midi, control, output, input, keyboards: HashSet::new(), controller }
    }

    pub fn follow(&mut self, client: &Client, routes: &Routes) {
        let sinks = outputs(client);
        let sink = pick(&sinks, &routes.output);
        self.output.follow(client, sink, sink.map(|g| pairs(&self.outputs, &g.ports)).unwrap_or_default());
        let sources = if routes.capture { inputs(client) } else { Vec::new() };
        let source = pick(&sources, &routes.input);
        let links = source.map(|g| pairs(&self.inputs, &g.ports)).unwrap_or_default();
        self.input.follow(client, source, links.into_iter().map(|(ours, theirs)| (theirs, ours)).collect());
        self.follow_midi(client, routes);
        self.follow_controller(client, routes.controller.as_deref());
    }

    fn follow_controller(&mut self, client: &Client, port: Option<&str>) {
        let port = port.filter(|p| client.port_by_name(p).is_some());
        let [control_in, control_out] = &self.control;
        let mut links = Vec::new();
        if let Some(port) = port {
            links.push((port.to_string(), control_in.clone()));
            let inputs = client.ports(None, Some(MIDI), PortFlags::IS_INPUT | PortFlags::IS_PHYSICAL);
            links.extend(way_back(port, &inputs).map(|back| (control_out.clone(), back)));
        }
        let ports = links.iter().flat_map(|l| [l.0.clone(), l.1.clone()]).collect();
        let target = port.map(|p| Group { name: p.into(), ports });
        self.controller.follow(client, target.as_ref(), links);
    }

    fn follow_midi(&mut self, client: &Client, routes: &Routes) {
        let mut present = if routes.midi { controllers(client) } else { Vec::new() };
        present.retain(|p| routes.controller.as_ref() != Some(p));
        for gone in self.keyboards.iter().filter(|p| !present.contains(p)) {
            let _ = client.disconnect_ports_by_name(gone, &self.midi);
        }
        for new in present.iter().filter(|p| !self.keyboards.contains(*p)) {
            let _ = client.connect_ports_by_name(new, &self.midi);
        }
        self.keyboards = present.into_iter().collect();
    }

    pub fn keyboards(&self, client: &Client) -> Vec<String> {
        let own = client.name();
        let ports = client.port_by_name(&self.midi).and_then(|p| p.get_connections().ok()).unwrap_or_default();
        let mut names: Vec<String> = ports.iter().filter(|p| p.split(':').next() != Some(own)).map(|p| device_name(p)).collect();
        names.sort();
        names.dedup();
        names
    }

    pub fn is_heard(&self, client: &Client) -> bool {
        let linked = |name: &String| client.port_by_name(name).and_then(|p| p.connected_count().ok()).is_some_and(|n| n > 0);
        self.outputs.iter().any(linked)
    }

    pub fn round_trip(&self, client: &Client, input: Option<&str>) -> usize {
        round_trip(client, input.unwrap_or(&self.inputs[0]), &self.outputs[0])
    }

    pub fn links(&self) -> impl Iterator<Item = &(String, String)> {
        self.output.links.iter().chain(&self.input.links).chain(&self.controller.links)
    }

    pub fn has_controller(&self, client: &Client) -> bool {
        let port = client.port_by_name(&self.control[1]);
        port.and_then(|p| p.connected_count().ok()).is_some_and(|count| count > 0)
    }

    pub fn output(&self) -> Option<&str> {
        self.output.target.as_ref().map(|t| t.name.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keyboard_is_called_by_its_own_name() {
        let names = [
            ("Midi-Bridge:Roland Digital Piano: MIDI 1 (capture)", "Roland Digital Piano"),
            ("Midi-Bridge:Keys (capture): Keys MIDI 1", "Keys"),
            ("a2j:Grid 8x8 [28] (capture): Grid 8x8 MIDI 1", "Grid 8x8"),
            ("system:midi_capture_1", "midi_capture_1"),
            ("Virtual Keyboard:out_1", "Virtual Keyboard"),
        ];
        names.iter().for_each(|(port, name)| assert_eq!(device_name(port), *name));
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn devices_are_told_apart_from_programs() {
        let ports = names(&[
            "Headphones:playback_FL",
            "Headphones:playback_FR",
            "Card:AUX0",
            "Card:AUX1",
            "Meter:input_0",
            "Speaker:playback_MONO",
        ]);
        let groups = group(&ports, &names(&["Card:AUX0", "Card:AUX1"]), "playback");
        assert_eq!(groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Headphones", "Card", "Speaker"]);
        assert_eq!(pick(&groups, &Route::System).unwrap().name, "Headphones");
        assert_eq!(pick(&groups, &Route::Named("Card".into())).unwrap().ports.len(), 2);
        assert!(pick(&groups, &Route::Named("Gone".into())).is_none());
        assert!(pick(&groups, &Route::Manual).is_none());
    }

    #[test]
    fn one_port_carries_both_sides() {
        let ours = ["l".to_string(), "r".to_string()];
        let to = |theirs: &[&str]| pairs(&ours, &names(theirs)).into_iter().map(|p| p.1).collect::<Vec<_>>();
        assert_eq!(to(&["a"]), ["a", "a"]);
        assert_eq!(to(&["a", "b", "c"]), ["a", "b"]);
        assert!(to(&[]).is_empty());
    }
}
