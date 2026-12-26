use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use iced::{Point, Size, Subscription, Task};
use zest_host_ipc::{CatalogEntry, Scan};
use crate::bay::{Move, Sessions};
use crate::insert_view::{insert_name, is_insert};
use zeststepper_audio::{AudioDevice, Capture, DeviceInfo, Group, Recording, Routes, TrackPort, track_ports};
use zeststepper_engine::{Controller, PlayMode, StretchKey};
use zeststepper_link::{ActionDef, BayCommand, ZestBay};
use zeststepper_model::note_tools::Property;
use zeststepper_model::{
    Channel, ChannelId, ClipId, ClipSource, History, LaneId, ParamTarget, Pattern, PatternId, Project, SampleId, SlotId, TrackId, TrackSource,
};

use crate::NAME;
use crate::analysis::Analyser;
use crate::browser::{Browser, Listed, list_devices};
use crate::dialogs::Dialog;
use crate::drag::Load;
use crate::editor::Editor;
use crate::launch::Launches;
use crate::message::{Dock, Message, Popup};
use crate::motion::Motions;
use crate::notes::NotesView;
use crate::record::{PressedKeys, Recorder};
use crate::samples::{self, Samples};
use crate::settings::{self, Settings};
use crate::song::SongView;
use crate::sound::EngineSource;
use crate::theme;

pub struct OwnFolder(PathBuf);

impl OwnFolder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        Self(std::env::temp_dir().join(format!("zeststepper-app-{}-{number}", std::process::id())))
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for OwnFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub silent: bool,
    pub isolated: bool,
    pub open: Option<PathBuf>,
}

const MENDING: Duration = Duration::from_secs(12);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MeterKey {
    Channel(ChannelId),
    Track(TrackId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Notes,
    Song,
    Patch,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Learning {
    Param(ParamTarget),
    Global(&'static str),
}

pub struct Toast {
    pub text: String,
    pub is_error: bool,
    pub until: Instant,
}

pub struct App {
    pub history: History,
    pub path: Option<PathBuf>,
    pub controller: Controller,
    pub device: AudioDevice,
    pub info: DeviceInfo,
    pub capture: Option<Capture>,
    pub audio_takes: Vec<(Option<TrackId>, Recording)>,
    pub sources: Vec<Group>,
    pub is_separating: bool,
    pub own: Option<OwnFolder>,
    pub samples: Samples,
    pub(crate) recorder: Recorder,
    pub(crate) midi_seen: (u32, Option<Instant>),
    pub keyboards: Vec<String>,
    pub(crate) pressed_keys: PressedKeys,
    pub placing: HashMap<SampleId, (f64, Option<LaneId>)>,
    pub settings: Settings,
    pub options: Options,
    pub song_mode: bool,
    pub record: bool,
    pub record_audio: bool,
    pub play_from: f64,
    pub pattern: PatternId,
    pub channel: Option<ChannelId>,
    pub track: TrackId,
    pub slot: Option<SlotId>,
    pub sound_clip: Option<ClipId>,
    pub motions: Motions,
    pub moving: HashMap<ParamTarget, f32>,
    pub learning: Option<Learning>,
    pub choosing_keys: Option<&'static str>,
    pub taps: Vec<Instant>,
    pub stretching: HashSet<StretchKey>,
    pub stretched_at: (u64, u64),
    pub dock: Dock,
    pub dock_height: f32,
    pub browser_open: bool,
    pub browser: Browser,
    pub analyser: Analyser,
    pub launches: Launches,
    pub editor: Option<Editor>,
    pub windows: crate::windows::Windows,
    pub played: zeststepper_engine::live::Memory,
    pub(crate) auditions: Vec<(ChannelId, u8)>,
    pub desk: Option<crate::script_view::Desk>,
    pub surface: Option<crate::surface::Script>,
    pub controller_names: Vec<String>,
    answered: Option<u32>,
    pub(crate) desktop: (Instant, Option<std::time::SystemTime>),
    pub pick: crate::patch_view::Pick,
    pub pad_bank: u8,
    pub shows_wires: bool,
    pub copied_sound: Option<Arc<zeststepper_dsp::Sample>>,
    pub playing_page: bool,
    pub rack_graph: Option<Property>,
    pub rack_group: Option<String>,
    pub rack_from: f64,
    pub plugin_search: String,
    pub notes: NotesView,
    pub song: SongView,
    pub focus: Focus,
    pub popup: Option<(Popup, Point)>,
    pub dragged: Option<(Load, String)>,
    pub dropped: Option<(Load, String)>,
    pub arriving: Option<Instant>,
    pub dialog: Option<Dialog>,
    pub toasts: Vec<Toast>,
    pub hint: Option<ParamTarget>,
    pub meters: HashMap<MeterKey, (f32, f32)>,
    pub bay: Option<ZestBay>,
    pub(crate) mended: HashSet<(String, String)>,
    pub(crate) links: Vec<(String, String)>,
    pub(crate) linked_at: Instant,
    pub(crate) remote: Option<std::sync::mpsc::Receiver<String>>,
    pub bay_running: bool,
    pub bay_sessions: Sessions,
    pub moves: Vec<Move>,
    pub last_ticket: u64,
    pub catalog: Vec<CatalogEntry>,
    pub programs: HashMap<ChannelId, u8>,
    pub devices: Vec<Listed>,
    pub scan: Option<Scan>,
    pub scan_progress: Option<(usize, usize)>,
    pub size: Size,
    pub held: HashMap<iced::keyboard::key::Code, (ChannelId, u8)>,
    pub octave: i32,
    pub autosaved: (Instant, u64),
    pub last_retry: Instant,
    pub last_connect: Instant,
    pub sound_names: (Vec<String>, Vec<String>),
    pub after_save: Option<crate::message::After>,
}

fn open_audio(options: &Options) -> (Controller, AudioDevice, DeviceInfo, Option<Capture>) {
    let mut controller = None;
    let mut make = |rate: f32| {
        let (new, engine) = Controller::new(rate, zeststepper_link::host_program(), Arc::new(|| {}), false);
        controller = Some(new);
        EngineSource::new(engine)
    };
    let opened = match options.silent {
        true => Err("sound is switched off".to_string()),
        false => AudioDevice::open(NAME, &mut make),
    };
    let (device, info, capture) = match opened {
        Ok((device, info, capture)) => (device, info, Some(capture)),
        Err(message) => {
            log::warn!("No sound: {message}");
            let (device, info) = AudioDevice::null(make(zeststepper_audio::device::NULL_RATE));
            (device, info, None)
        }
    };
    let controller = controller.expect("the controller is made with the device");
    (controller, device, info, capture)
}

impl App {
    pub fn boot(options: Options) -> (Self, Task<Message>) {
        let settings = match options.isolated {
            true => Settings { sample_folders: Vec::new(), ..Settings::default() },
            false => Settings::load(),
        };
        theme::choose(&settings.palette);
        let (controller, device, info, capture) = open_audio(&options);
        let project = Project::starter();
        let (pattern, channel, track) = (project.patterns[0].id, project.channels[0].id, project.tracks[0].id);
        let catalog = if options.isolated { None } else { settings::load_catalog() };
        let analyser = Analyser::new(controller.rate());
        let mut app = Self {
            history: History::new(project),
            path: None,
            controller,
            device,
            info,
            capture,
            audio_takes: Vec::new(),
            sources: Vec::new(),
            is_separating: false,
            own: options.isolated.then(OwnFolder::new),
            samples: Samples::default(),
            recorder: Recorder::default(),
            midi_seen: (0, None),
            keyboards: Vec::new(),
            pressed_keys: PressedKeys::default(),
            placing: HashMap::new(),
            song_mode: false,
            record: false,
            record_audio: false,
            play_from: 0.0,
            pattern,
            channel: Some(channel),
            track,
            slot: None,
            sound_clip: None,
            motions: Motions::default(),
            moving: HashMap::new(),
            learning: None,
            choosing_keys: None,
            taps: Vec::new(),
            stretching: HashSet::new(),
            stretched_at: (0, 0),
            dock: Dock::Rack,
            dock_height: 380.0,
            browser_open: true,
            browser: Browser::new(&settings),
            analyser,
            launches: Launches::default(),
            editor: None,
            windows: Default::default(),
            played: Default::default(),
            auditions: Vec::new(),
            desk: None,
            surface: None,
            controller_names: Vec::new(),
            answered: None,
            desktop: (Instant::now(), theme::desktop_changed()),
            pick: Default::default(),
            pad_bank: 0,
            shows_wires: false,
            copied_sound: None,
            playing_page: false,
            rack_graph: None,
            rack_group: None,
            rack_from: 0.0,
            plugin_search: String::new(),
            notes: NotesView::default(),
            song: SongView::new(ClipSource::Pattern(pattern)),
            focus: Focus::Song,
            popup: None,
            dragged: None,
            dropped: None,
            arriving: None,
            dialog: None,
            toasts: Vec::new(),
            hint: None,
            meters: HashMap::new(),
            bay: (!options.isolated).then(|| {
                let bay = ZestBay::watch(|| {});
                let action = |(id, name): (&str, &str)| ActionDef { id: id.into(), label: name.into() };
                bay.offer(crate::remote::commands().map(action).collect(), || {});
                bay
            }),
            mended: HashSet::new(),
            links: Vec::new(),
            linked_at: Instant::now(),
            remote: if options.isolated { None } else { crate::remote::listen(&crate::remote::socket()) },
            bay_running: false,
            bay_sessions: Sessions::default(),
            moves: Vec::new(),
            last_ticket: 0,
            devices: list_devices(catalog.as_deref().unwrap_or_default()),
            catalog: catalog.clone().unwrap_or_default(),
            programs: HashMap::new(),
            scan: None,
            scan_progress: None,
            size: Size::new(1500.0, 920.0),
            held: HashMap::new(),
            octave: 0,
            autosaved: (Instant::now(), 0),
            last_retry: Instant::now(),
            last_connect: Instant::now(),
            sound_names: Default::default(),
            after_save: None,
            settings,
            options: options.clone(),
        };
        app.device.set_shares_transport(app.settings.shares_transport);
        app.connect_sound();
        app.load_surface();
        app.sync();
        app.controller.set_live_channel(app.channel);
        if catalog.is_none() && !options.isolated {
            app.rescan();
        }
        let task = match options.open {
            Some(path) => app.open_any(path),
            None => Task::none(),
        };
        (app, Task::batch([task, iced::system::theme().map(Message::DesktopMode)]))
    }

    pub fn title(&self) -> String {
        let changed = if self.history.is_changed() { "*" } else { "" };
        format!("{changed}{} - {NAME}", self.project_name())
    }

    pub fn project_name(&self) -> String {
        let name = self.path.as_ref().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().into_owned());
        let given = Some(&self.project().name).filter(|n| !n.trim().is_empty()).cloned();
        name.or(given).unwrap_or_else(|| "Untitled".into())
    }

    pub fn project(&self) -> &Arc<Project> {
        self.history.project()
    }

    pub fn current_pattern(&self) -> &Arc<Pattern> {
        let project = self.project();
        project.pattern(self.pattern).unwrap_or(&project.patterns[0])
    }

    pub fn current_channel(&self) -> Option<&Channel> {
        self.channel.and_then(|id| self.project().channel(id))
    }

    pub fn mode(&self) -> PlayMode {
        if self.song_mode { PlayMode::Song } else { PlayMode::Pattern(self.pattern) }
    }

    pub fn width(&self) -> f32 {
        self.size.width / self.settings.scale
    }

    pub fn main_width(&self) -> f32 {
        self.width() - if self.browser_open { crate::browser::WIDTH + 1.0 } else { 0.0 }
    }

    pub fn is_playing(&self) -> bool {
        self.controller.shared.is_playing()
    }

    pub fn tick(&self) -> f64 {
        self.controller.shared.tick.load()
    }

    pub fn track_ports(&self) -> Vec<TrackPort> {
        let end = |s: &TrackSource| track_ports::End { name: s.name.clone(), left: s.left, right: s.right };
        let port = |t: &zeststepper_model::MixerTrack, is_input| {
            let other = t.source.as_ref().filter(|_| is_input).map(end);
            TrackPort { track: t.id.0, name: t.name.clone(), is_input, other }
        };
        let tracks = self.project().tracks.iter();
        let own = tracks.clone().flat_map(|t| [t.takes_in.then(|| port(t, true)), t.gives_out.then(|| port(t, false))]).flatten();
        let inserts = tracks.flat_map(|t| t.slots.iter().filter(|s| is_insert(&s.device)).map(move |s| (t, s)));
        let ends = inserts.flat_map(|(t, s)| {
            [(true, &s.comes_from), (false, &s.goes_to)].map(|(is_input, other)| {
                TrackPort { track: s.id.0, name: insert_name(t), is_input, other: other.as_ref().map(end) }
            })
        });
        own.chain(ends).collect()
    }

    pub fn sync(&mut self) {
        let ports = self.track_ports();
        self.device.set_track_ports(&ports);
        if self.launches.on {
            let project = self.launched_project();
            return self.controller.sync(&project, PlayMode::Song, &self.samples.bank);
        }
        let mode = self.mode();
        self.controller.sync(self.history.project(), mode, &self.samples.bank);
    }

    pub fn edit<R>(&mut self, label: &str, change: impl FnOnce(&mut Project) -> R) -> R {
        let result = self.history.edit(label, change);
        self.after_edit();
        result
    }

    pub fn drag_edit<R>(&mut self, key: &str, label: &str, change: impl FnOnce(&mut Project) -> R) -> R {
        let result = self.history.edit_gesture(key, label, change);
        self.after_edit();
        result
    }

    pub fn after_edit(&mut self) {
        let project = self.history.project();
        if project.pattern(self.pattern).is_none() {
            self.pattern = project.patterns[0].id;
        }
        if self.channel.is_none_or(|id| project.channel(id).is_none()) {
            self.channel = project.channels.first().map(|c| c.id);
            self.controller.set_live_channel(self.channel.filter(|_| !self.launches.pads));
        }
        if project.track(self.track).is_none() {
            self.track = project.master().id;
        }
        if self.slot.is_some_and(|id| project.slot(id).is_none()) {
            self.slot = None;
        }
        if self.sound_clip.is_some_and(|id| !project.clips.iter().any(|c| c.id == id)) {
            self.sound_clip = None;
        }
        self.song.selected.retain(|id| project.clips.iter().any(|c| c.id == *id));
        self.sync();
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), false, 4);
    }

    pub fn error(&mut self, text: impl Into<String>) {
        let text = text.into();
        log::warn!("{text}");
        self.push_toast(text, true, 10);
    }

    fn push_toast(&mut self, text: String, is_error: bool, seconds: u64) {
        self.toasts.retain(|t| t.text != text);
        self.toasts.push(Toast { text, is_error, until: Instant::now() + Duration::from_secs(seconds) });
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }

    pub fn load_samples(&mut self, mut data: zeststepper_model::file::SampleData) -> Task<Message> {
        let wanted: Vec<_> = self.project().samples.iter().filter(|s| !self.samples.knows(s.id)).cloned().collect();
        Task::batch(wanted.into_iter().map(|sample| {
            let data = data.remove(&sample.id);
            Task::perform(crate::files::blocking(move || samples::load(sample.id, sample.path, data)), Message::SampleLoaded)
        }))
    }

    pub fn restart_audio(&mut self) {
        self.last_retry = Instant::now();
        let states = self.controller.plugins.save_states(None, Duration::from_millis(500));
        self.plugin_notices(states);
        let (controller, device, info, capture) = open_audio(&self.options);
        self.controller = controller;
        self.device = device;
        self.info = info;
        self.capture = capture;
        self.device.set_shares_transport(self.settings.shares_transport);
        self.answered = None;
        self.connect_sound();
        self.sync();
        self.choose_live();
    }

    pub fn connect_sound(&mut self) {
        let ports = self.track_ports();
        self.device.set_track_ports(&ports);
        self.last_connect = Instant::now();
        self.device.follow(&Routes {
            output: self.settings.output.clone(),
            input: self.settings.input.clone(),
            capture: self.record_audio,
            midi: self.settings.hears_keyboards,
            controller: self.settings.controller_port.clone().filter(|_| !self.settings.controller_script.is_empty()),
        });
        self.mend_links();
        self.keyboards = self.device.keyboards();
        self.info = self.device.info();
        let answered = std::mem::replace(&mut self.answered, self.device.controller());
        if self.answered.is_some() && self.answered != answered && self.surface.is_some() {
            self.load_surface();
        }
        if matches!(self.dialog, Some(Dialog::Settings)) {
            self.sound_names = (self.device.outputs(), self.device.inputs());
        }
        if matches!(self.dialog, Some(Dialog::Midi)) {
            self.controller_names = self.device.controllers();
        }
    }

    fn mend_links(&mut self) {
        let links = self.device.links();
        if links != self.links {
            self.linked_at = Instant::now();
            self.links = links;
        }
        let Some(bay) = self.bay.as_ref().filter(|_| self.bay_running) else { return };
        let gone: Vec<_> = self.mended.iter().filter(|l| !self.links.contains(l)).cloned().collect();
        for link in gone {
            self.mended.remove(&link);
            bay.send(BayCommand::Disconnect { from: link.0, to: link.1 });
        }
        if self.linked_at.elapsed() > MENDING {
            return;
        }
        for link in self.links.iter().filter(|l| !self.device.is_linked(l)) {
            if self.mended.insert(link.clone()) {
                log::info!("Asking ZestBay for {} -> {}", link.0, link.1);
                bay.send(BayCommand::Connect { from: link.0.clone(), to: link.1.clone() });
            }
        }
    }

    pub fn rescan(&mut self) {
        let Some(program) = zeststepper_link::host_program() else {
            self.error("Plugins cannot be used: the program zeststepper-plugin-host is not installed");
            return;
        };
        let shared = zeststepper_link::bay_plugin_folders(&self.bay_files());
        match zest_host_ipc::scan(&program, &self.settings.plugin_paths(&shared), || {}) {
            Ok(scan) => {
                self.scan = Some(scan);
                self.scan_progress = Some((0, 0));
            }
            Err(e) => self.error(format!("The plugin scan could not start: {e}")),
        }
    }

    pub fn is_busy(&self) -> bool {
        self.is_playing()
            || !self.audio_takes.is_empty()
            || self.editor.as_ref().is_some_and(|e| e.playhead().is_some())
            || self.scan.is_some()
            || self.meters.values().any(|m| m.0 > 1e-3 || m.1 > 1e-3)
            || matches!(&self.dialog, Some(Dialog::Export(form)) if form.job.is_some())
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let every = Duration::from_millis(if self.is_busy() { 16 } else { 60 });
        Subscription::batch([
            iced::time::every(every).map(|_| Message::Tick),
            iced::event::listen_with(crate::keys::listen),
            iced::system::theme_changes().map(Message::DesktopMode),
        ])
    }

    pub fn level(&self, key: MeterKey) -> (f32, f32) {
        self.meters.get(&key).copied().unwrap_or_default()
    }
}
