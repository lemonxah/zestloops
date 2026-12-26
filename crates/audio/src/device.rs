use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::capture::Capture;
use crate::helpers::Helpers;
use crate::jack_device::JackDevice;
use crate::routes::{Group, Routes};
use crate::surface::Surface;
use crate::track_ports::TrackPort;

pub const NULL_RATE: f32 = 48_000.0;
const NULL_FRAMES: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Midi {
    pub offset: u32,
    pub data: [u8; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    pub playing: bool,
    pub recording: bool,
    pub quarter: f64,
    pub seconds: f64,
    pub bpm: f64,
    pub beats: u32,
    pub unit: u32,
}

pub trait Source: Send + 'static {
    fn render(&mut self, left: &mut [f32], right: &mut [f32], midi: &[Midi]);
    fn position(&self) -> Position;
    fn sent_midi(&self, _to: &mut dyn FnMut(Midi)) {}
    fn set_playing(&mut self, on: bool);
    fn helpers(&self) -> Option<Helpers> {
        None
    }
    fn track_input(&mut self, _track: u64, _left: &[f32], _right: &[f32], _is_fed: bool) {}
    fn track_output(&mut self, _track: u64, left: &mut [f32], right: &mut [f32]) {
        left.fill(0.0);
        right.fill(0.0);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceInfo {
    pub name: String,
    pub rate: f32,
    pub frames: u32,
    pub connected: bool,
    pub output: Option<String>,
}

pub enum AudioDevice {
    Jack(Box<JackDevice>),
    Null(NullDevice),
}

pub struct NullDevice {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl NullDevice {
    fn start(mut source: impl Source) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let thread = std::thread::spawn(move || {
            let (mut left, mut right) = ([0.0; NULL_FRAMES], [0.0; NULL_FRAMES]);
            let block = Duration::from_secs_f64(NULL_FRAMES as f64 / NULL_RATE as f64);
            let mut next = Instant::now();
            while !stopping.load(Ordering::Relaxed) {
                source.render(&mut left, &mut right, &[]);
                next += block;
                let now = Instant::now();
                if next > now {
                    std::thread::sleep(next - now);
                } else {
                    next = now;
                }
            }
        });
        Self { stop, thread: Some(thread) }
    }
}

impl Drop for NullDevice {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl AudioDevice {
    pub fn open<S: Source>(name: &str, make: impl FnOnce(f32) -> S) -> Result<(Self, DeviceInfo, Capture), String> {
        let client = JackDevice::connect(name)?;
        let source = make(client.rate());
        let (device, capture) = client.start(source)?;
        let info = device.info();
        Ok((Self::Jack(Box::new(device)), info, capture))
    }

    pub fn null(source: impl Source) -> (Self, DeviceInfo) {
        (Self::Null(NullDevice::start(source)), Self::null_info())
    }

    fn null_info() -> DeviceInfo {
        let name = "No sound card".into();
        DeviceInfo { name, rate: NULL_RATE, frames: NULL_FRAMES as u32, connected: false, output: None }
    }

    pub fn info(&self) -> DeviceInfo {
        match self {
            Self::Jack(device) => device.info(),
            Self::Null(_) => Self::null_info(),
        }
    }

    pub fn is_real(&self) -> bool {
        matches!(self, Self::Jack(_))
    }

    pub fn follow(&mut self, routes: &Routes) {
        if let Self::Jack(device) = self {
            device.follow(routes);
        }
    }

    pub fn surface(&mut self) -> Option<&mut Surface> {
        match self {
            Self::Jack(device) => Some(device.surface()),
            Self::Null(_) => None,
        }
    }

    pub fn controller(&self) -> Option<u32> {
        if let Self::Jack(device) = self { device.controller() } else { None }
    }

    pub fn keyboards(&self) -> Vec<String> {
        match self {
            Self::Jack(device) => device.keyboards(),
            Self::Null(_) => Vec::new(),
        }
    }

    pub fn controllers(&self) -> Vec<String> {
        match self {
            Self::Jack(device) => device.controllers(),
            Self::Null(_) => Vec::new(),
        }
    }

    pub fn set_track_ports(&mut self, wanted: &[TrackPort]) {
        if let Self::Jack(device) = self {
            device.set_track_ports(wanted);
        }
    }

    pub fn round_trip(&self, track: Option<u64>) -> usize {
        match self {
            Self::Jack(device) => device.round_trip(track),
            Self::Null(_) => 0,
        }
    }

    pub fn track_capture(&mut self, track: u64) -> Option<&mut Capture> {
        match self {
            Self::Jack(device) => device.track_capture(track),
            Self::Null(_) => None,
        }
    }

    pub fn links(&self) -> Vec<(String, String)> {
        match self {
            Self::Jack(device) => device.links(),
            Self::Null(_) => Vec::new(),
        }
    }

    pub fn is_linked(&self, link: &(String, String)) -> bool {
        match self {
            Self::Jack(device) => device.is_linked(link),
            Self::Null(_) => true,
        }
    }

    pub fn sources(&self) -> Vec<Group> {
        match self {
            Self::Jack(device) => device.sources(),
            Self::Null(_) => Vec::new(),
        }
    }

    pub fn sinks(&self) -> Vec<Group> {
        match self {
            Self::Jack(device) => device.sinks(),
            Self::Null(_) => Vec::new(),
        }
    }

    pub fn outputs(&self) -> Vec<String> {
        self.names(JackDevice::outputs)
    }

    pub fn inputs(&self) -> Vec<String> {
        self.names(JackDevice::inputs)
    }

    fn names(&self, list: fn(&JackDevice) -> Vec<Group>) -> Vec<String> {
        match self {
            Self::Jack(device) => list(device).into_iter().map(|g| g.name).collect(),
            Self::Null(_) => Vec::new(),
        }
    }

    pub fn is_alive(&self) -> bool {
        match self {
            Self::Jack(device) => device.is_alive(),
            Self::Null(_) => true,
        }
    }

    pub fn overruns(&self) -> u32 {
        match self {
            Self::Jack(device) => device.overruns(),
            Self::Null(_) => 0,
        }
    }

    pub fn set_shares_transport(&self, on: bool) {
        if let Self::Jack(device) = self {
            device.set_shares_transport(on);
        }
    }
}
