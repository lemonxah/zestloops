use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

use jack::{AsyncClient, AudioIn, AudioOut, Client, ClientOptions, Control, MidiIn, MidiOut, Port, PortId, ProcessScope, RawMidi};
use jack_sys as j;

use crate::capture::{self, Capture, CaptureInput};
use crate::device::{DeviceInfo, Midi, Position, Source};
use crate::routes::{self, Group, Routes, Wiring};
use crate::helpers::HelperThreads;
use crate::surface::{Surface, SurfacePorts, controllers};
use crate::track_ports::{self, Playing, Ports, TrackPort};

const MIDI: usize = 1024;
const SETTLE: u32 = 200;
const TICKS: f64 = 1920.0;

#[derive(Default)]
struct State {
    dead: AtomicBool,
    overruns: AtomicU32,
    shares: AtomicBool,
    playing: AtomicBool,
    quarter: AtomicU64,
    bpm: AtomicU64,
    beats: AtomicU32,
    unit: AtomicU32,
    answered: AtomicU32,
}

struct Notices {
    state: Arc<State>,
    control_out: String,
}

impl jack::NotificationHandler for Notices {
    unsafe fn shutdown(&mut self, _: jack::ClientStatus, _: &str) {
        self.state.dead.store(true, Relaxed);
    }

    fn xrun(&mut self, _: &Client) -> Control {
        self.state.overruns.fetch_add(1, Relaxed);
        Control::Continue
    }

    fn ports_connected(&mut self, client: &Client, a: PortId, b: PortId, are_connected: bool) {
        let is_ours = |id| client.port_by_id(id).and_then(|p| p.name().ok()).is_some_and(|name| name == self.control_out);
        if are_connected && (is_ours(a) || is_ours(b)) {
            self.state.answered.fetch_add(1, Relaxed);
        }
    }
}

struct Process<S> {
    source: S,
    state: Arc<State>,
    outputs: [Port<AudioOut>; 2],
    inputs: [Port<AudioIn>; 2],
    midi: Port<MidiIn>,
    midi_out: Port<MidiOut>,
    surface: SurfacePorts,
    tracks: Playing,
    events: Vec<Midi>,
    capture: CaptureInput,
    was_playing: bool,
    was_rolling: bool,
    settling: u32,
    told: (f64, u32, u32, f64),
}

impl<S: Source> Process<S> {
    fn follow_transport(&mut self, client: &Client) {
        if !self.state.shares.load(Relaxed) {
            return;
        }
        let transport = client.transport();
        let rolling = !matches!(transport.query_state(), Ok(jack::TransportState::Stopped) | Err(_));
        let position = self.source.position();
        if position.playing != self.was_playing {
            self.was_playing = position.playing;
            self.settling = SETTLE;
            if position.playing {
                let _ = transport.locate((position.seconds * client.sample_rate() as f64).max(0.0) as u32);
                let _ = transport.start();
            } else {
                let _ = transport.stop();
            }
        } else if self.settling > 0 {
            self.settling = if rolling == self.was_playing { 0 } else { self.settling - 1 };
        } else if rolling != self.was_rolling && rolling != position.playing {
            self.source.set_playing(rolling);
            self.was_playing = rolling;
        }
        let place = (position.bpm, position.beats, position.unit, position.quarter);
        if !position.playing && !rolling && self.settling == 0 && place != self.told {
            let _ = transport.locate((position.seconds * client.sample_rate() as f64).max(0.0) as u32);
        }
        self.told = place;
        self.was_rolling = rolling;
    }

    fn publish(&self, position: &Position) {
        let state = &self.state;
        state.playing.store(position.playing, Relaxed);
        state.quarter.store(position.quarter.to_bits(), Relaxed);
        state.bpm.store(position.bpm.to_bits(), Relaxed);
        state.beats.store(position.beats, Relaxed);
        state.unit.store(position.unit, Relaxed);
    }
}

impl<S: Source> jack::ProcessHandler for Process<S> {
    fn process(&mut self, client: &Client, scope: &ProcessScope) -> Control {
        self.follow_transport(client);
        self.events.clear();
        for message in self.midi.iter(scope) {
            if let (Some(&status), true) = (message.bytes.first(), self.events.len() < self.events.capacity()) {
                let at = |i: usize| message.bytes.get(i).copied().unwrap_or(0);
                if message.bytes.len() <= 3 {
                    self.events.push(Midi { offset: message.time, data: [status, at(1), at(2)] });
                }
            }
        }
        let position = self.source.position();
        self.publish(&position);
        let [left, right] = &self.inputs;
        let rolling = position.playing && position.recording;
        self.capture.write(left.as_slice(scope), right.as_slice(scope), rolling, position.quarter);
        self.tracks.follow();
        self.tracks.read(&mut self.source, scope, rolling, position.quarter);
        let [left, right] = &mut self.outputs;
        self.source.render(left.as_mut_slice(scope), right.as_mut_slice(scope), &self.events);
        self.tracks.write(&mut self.source, scope);
        let mut writer = self.midi_out.writer(scope);
        self.source.sent_midi(&mut |message| {
            let length = if matches!(message.data[0] & 0xf0, 0xc0 | 0xd0) { 2 } else { 3 };
            let _ = writer.write(&RawMidi { time: message.offset, bytes: &message.data[..length] });
        });
        self.surface.process(scope);
        Control::Continue
    }
}

fn fill_position(state: &State, position: &mut j::jack_position_t) {
    let quarter = f64::from_bits(state.quarter.load(Relaxed));
    let (beats, unit) = (state.beats.load(Relaxed).max(1), state.unit.load(Relaxed).max(1));
    let beat = quarter.max(0.0) * unit as f64 / 4.0;
    let bar = (beat / beats as f64).floor();
    let in_bar = beat - bar * beats as f64;
    position.valid = j::JackPositionBBT;
    position.bar = bar as i32 + 1;
    position.beat = in_bar as i32 + 1;
    position.tick = (in_bar.fract() * TICKS) as i32;
    position.bar_start_tick = bar * beats as f64 * TICKS;
    position.beats_per_bar = beats as f32;
    position.beat_type = unit as f32;
    position.ticks_per_beat = TICKS;
    position.beats_per_minute = f64::from_bits(state.bpm.load(Relaxed)) * unit as f64 / 4.0;
}

unsafe extern "C" fn timebase(
    _: j::jack_transport_state_t,
    _: j::jack_nframes_t,
    position: *mut j::jack_position_t,
    _: libc::c_int,
    state: *mut c_void,
) {
    unsafe {
        if let (Some(state), Some(position)) = ((state as *const State).as_ref(), position.as_mut()) {
            fill_position(state, position);
        }
    }
}

trait Running: Send {
    fn client(&self) -> &Client;
}

struct Active<S: Source>(AsyncClient<Notices, Process<S>>);

impl<S: Source> Running for Active<S> {
    fn client(&self) -> &Client {
        self.0.as_client()
    }
}

pub struct JackClient {
    client: Client,
}

pub struct JackDevice {
    surface: Surface,
    running: Box<dyn Running>,
    state: Arc<State>,
    wiring: Wiring,
    ports: Ports,
    helpers: Option<HelperThreads>,
}

impl JackClient {
    pub fn rate(&self) -> f32 {
        self.client.sample_rate() as f32
    }

    pub fn start<S: Source>(self, source: S) -> Result<(JackDevice, Capture), String> {
        let client = self.client;
        let output = |name| client.register_port(name, AudioOut::default());
        let input = |name| client.register_port(name, AudioIn::default());
        let ports = (output("out_l"), output("out_r"), input("in_l"), input("in_r"));
        let (Ok(out_l), Ok(out_r), Ok(in_l), Ok(in_r)) = ports else {
            return Err("the audio server refused the ports".into());
        };
        let Ok(midi) = client.register_port("midi_in", MidiIn::default()) else {
            return Err("the audio server refused the MIDI port".into());
        };
        let Ok(midi_out) = client.register_port("midi_out", MidiOut::default()) else {
            return Err("the audio server refused the MIDI port".into());
        };
        let state = Arc::new(State::default());
        state.bpm.store(120f64.to_bits(), Relaxed);
        let names = [out_l.name(), out_r.name(), in_l.name(), in_r.name(), midi.name()];
        let [Ok(a), Ok(b), Ok(c), Ok(d), Ok(e)] = names else {
            return Err("the audio server gave the ports no names".into());
        };
        let (surface, own, control) = SurfacePorts::new(&client)?;
        let notices = Notices { state: state.clone(), control_out: control[1].clone() };
        let wiring = Wiring::new([a, b], [c, d], e, control);
        let (capture_input, capture) = capture::channel(client.sample_rate() as f32);
        let (tracks, ports) = track_ports::channel();
        let process = Process {
            source,
            state: state.clone(),
            outputs: [out_l, out_r],
            inputs: [in_l, in_r],
            midi,
            midi_out,
            surface,
            tracks,
            events: Vec::with_capacity(MIDI),
            capture: capture_input,
            was_playing: false,
            was_rolling: false,
            settling: 0,
            told: (0.0, 0, 0, 0.0),
        };
        let helpers = process.source.helpers();
        let running = client.activate_async(notices, process).map_err(|e| e.to_string())?;
        let mut device = JackDevice { running: Box::new(Active(running)), state, wiring, ports, helpers: None, surface: own };
        device.helpers = helpers.and_then(|h| HelperThreads::start(device.running.client(), h));
        Ok((device, capture))
    }
}

impl JackDevice {
    pub fn connect(name: &str) -> Result<JackClient, String> {
        crate::library::load();
        jack::set_logger(jack::LoggerType::None);
        let (client, _) = Client::new(name, ClientOptions::NO_START_SERVER).map_err(|e| e.to_string())?;
        Ok(JackClient { client })
    }

    pub fn info(&self) -> DeviceInfo {
        let client = self.running.client();
        DeviceInfo {
            name: client.name().to_string(),
            rate: client.sample_rate() as f32,
            frames: client.buffer_size(),
            connected: self.wiring.is_heard(client),
            output: self.wiring.output().map(str::to_string),
        }
    }

    pub fn follow(&mut self, routes: &Routes) {
        self.wiring.follow(self.running.client(), routes);
    }

    pub fn surface(&mut self) -> &mut Surface {
        &mut self.surface
    }

    pub fn controller(&self) -> Option<u32> {
        self.wiring.has_controller(self.running.client()).then(|| self.state.answered.load(Relaxed))
    }

    pub fn keyboards(&self) -> Vec<String> {
        self.wiring.keyboards(self.running.client())
    }

    pub fn controllers(&self) -> Vec<String> {
        controllers(self.running.client())
    }

    pub fn set_track_ports(&mut self, wanted: &[TrackPort]) {
        self.ports.follow(self.running.client(), wanted);
    }

    pub fn round_trip(&self, track: Option<u64>) -> usize {
        let client = self.running.client();
        let input = track.and_then(|track| self.ports.input_name(client, track));
        self.wiring.round_trip(client, input.as_deref())
    }

    pub fn track_capture(&mut self, track: u64) -> Option<&mut Capture> {
        self.ports.capture(track)
    }

    pub fn links(&self) -> Vec<(String, String)> {
        self.wiring.links().cloned().chain(self.ports.links(self.running.client())).collect()
    }

    pub fn is_linked(&self, link: &(String, String)) -> bool {
        routes::is_linked(self.running.client(), link)
    }

    pub fn sources(&self) -> Vec<Group> {
        routes::sources(self.running.client())
    }

    pub fn sinks(&self) -> Vec<Group> {
        routes::sinks(self.running.client())
    }

    pub fn outputs(&self) -> Vec<Group> {
        routes::outputs(self.running.client())
    }

    pub fn inputs(&self) -> Vec<Group> {
        routes::inputs(self.running.client())
    }

    pub fn is_alive(&self) -> bool {
        !self.state.dead.load(Relaxed)
    }

    pub fn overruns(&self) -> u32 {
        self.state.overruns.load(Relaxed)
    }

    pub fn set_shares_transport(&self, on: bool) {
        if self.state.shares.swap(on, Relaxed) == on {
            return;
        }
        let client = self.running.client().raw();
        let state = Arc::as_ptr(&self.state) as *mut c_void;
        let result = unsafe {
            match on {
                true => j::jack_set_timebase_callback(client, 1, Some(timebase), state),
                false => j::jack_release_timebase(client),
            }
        };
        if result != 0 {
            log::info!("Another program keeps the time of the shared transport");
        }
    }
}

impl Drop for JackDevice {
    fn drop(&mut self) {
        if let Some(helpers) = self.helpers.take() {
            helpers.stop(self.running.client());
        }
        if self.is_alive() && self.state.shares.load(Relaxed) {
            if self.state.playing.load(Relaxed) {
                let _ = self.running.client().transport().stop();
            }
            self.set_shares_transport(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_position_is_given_in_bars_beats_and_ticks() {
        let state = State::default();
        state.quarter.store(9.25f64.to_bits(), Relaxed);
        state.bpm.store(100f64.to_bits(), Relaxed);
        state.beats.store(6, Relaxed);
        state.unit.store(8, Relaxed);
        let mut position: j::jack_position_t = unsafe { std::mem::zeroed() };
        fill_position(&state, &mut position);
        let (bar, beat, tick) = (position.bar, position.beat, position.tick);
        assert_eq!((bar, beat, tick), (4, 1, 960));
        let bpm = position.beats_per_minute;
        assert_eq!(bpm, 200.0);
    }
}
