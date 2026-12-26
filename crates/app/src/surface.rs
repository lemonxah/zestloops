use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use iced::Task;
use rhai::module_resolvers::DummyModuleResolver;
use rhai::{AST, Array, CallFnOptions, Dynamic, Engine, FuncArgs, Map, Scope};
use zeststepper_audio::Packet;
use zeststepper_model::{MAX_STEPS, Project, TICKS_PER_STEP};

use crate::app::{App, MeterKey};
use crate::message::Message;
use crate::motion::GLOBALS;
use crate::params::{self, CHANNEL_VOLUME, PAN, VOLUME};

const WORK: u64 = 400_000;
const MOST_DEEDS: usize = 1024;
const MOST_TEXT: usize = 400;
const EXTENSION: &str = "rhai";
const LAST_WORDS: Duration = Duration::from_millis(40);

pub const BUILT_IN: [(&str, &str); 2] = [
    ("Eight faders", include_str!("../controllers/Eight faders.rhai")),
    ("Step grid", include_str!("../controllers/Step grid.rhai")),
];

#[derive(Debug, Clone, PartialEq)]
pub enum Deed {
    Run(String),
    Send(Vec<u8>),
    Set(String, f64),
    Track(usize, String, f64),
    Channel(usize, String, f64),
    Step(usize, usize, bool),
    Choose(&'static str, usize),
}

#[derive(Clone)]
pub struct Look {
    pub project: Arc<Project>,
    pub playing: bool,
    pub recording: bool,
    pub in_song: bool,
    pub beat: f64,
    pub step: i64,
    pub levels: Vec<f32>,
    pub chosen: [usize; 3],
    pub globals: BTreeMap<&'static str, f64>,
}

type Shared<T> = Rc<RefCell<T>>;

pub struct Script {
    pub name: String,
    pub error: Option<String>,
    pub printed: Shared<String>,
    engine: Engine,
    ast: AST,
    state: Dynamic,
    deeds: Shared<Vec<Deed>>,
    look: Shared<Look>,
}

fn index(number: i64) -> usize {
    usize::try_from(number).unwrap_or(usize::MAX)
}

fn number(value: &Dynamic) -> f64 {
    let on = value.as_bool().map(|on| on as u8 as f64);
    value.as_float().or_else(|_| value.as_int().map(|v| v as f64)).or(on).unwrap_or(0.0).clamp(0.0, 1.0)
}

fn register_reading(engine: &mut Engine, look: &Shared<Look>) {
    let l = look.clone();
    engine.register_fn("is_playing", move || l.borrow().playing);
    let l = look.clone();
    engine.register_fn("is_recording", move || l.borrow().recording);
    let l = look.clone();
    engine.register_fn("is_song", move || l.borrow().in_song);
    let l = look.clone();
    engine.register_fn("beat", move || l.borrow().beat);
    let l = look.clone();
    engine.register_fn("step", move || l.borrow().step);
    let l = look.clone();
    engine.register_fn("tracks", move || l.borrow().project.tracks.len() as i64);
    let l = look.clone();
    engine.register_fn("channels", move || l.borrow().project.channels.len() as i64);
    let l = look.clone();
    engine.register_fn("patterns", move || l.borrow().project.patterns.len() as i64);
    for (i, name) in ["track", "channel", "pattern"].into_iter().enumerate() {
        let l = look.clone();
        engine.register_fn(name, move || l.borrow().chosen[i] as i64);
    }
    let l = look.clone();
    engine.register_fn("steps", move || {
        let look = l.borrow();
        look.project.patterns.get(look.chosen[2]).map_or(16, |p| p.steps as i64)
    });
    let l = look.clone();
    engine.register_fn("is_step", move |channel: i64, step: i64| {
        let look = l.borrow();
        let pattern = look.project.patterns.get(look.chosen[2]);
        let notes = pattern.zip(look.project.channels.get(index(channel))).map(|(p, c)| p.notes_of(c.id));
        notes.is_some_and(|notes| notes.iter().any(|n| n.step_index() == index(step)))
    });
    let l = look.clone();
    engine.register_fn("level", move |track: i64| l.borrow().levels.get(index(track)).copied().unwrap_or(0.0) as f64);
    let l = look.clone();
    engine.register_fn("track_name", move |i: i64| l.borrow().project.tracks.get(index(i)).map_or(String::new(), |t| t.name.clone()));
    let l = look.clone();
    engine.register_fn("channel_name", move |i: i64| l.borrow().project.channels.get(index(i)).map_or(String::new(), |c| c.name.clone()));
    let l = look.clone();
    engine.register_fn("get", move |what: &str| l.borrow().globals.get(what).copied().unwrap_or(0.0));
    let l = look.clone();
    engine.register_fn("get_track", move |i: i64, what: &str| {
        let look = l.borrow();
        look.project.tracks.get(index(i)).map_or(0.0, |t| match what {
            "volume" => VOLUME.to_unit(t.volume) as f64,
            "pan" => PAN.to_unit(t.pan) as f64,
            "mute" => t.mute as u8 as f64,
            "solo" => t.solo as u8 as f64,
            _ => 0.0,
        })
    });
    let l = look.clone();
    engine.register_fn("get_channel", move |i: i64, what: &str| {
        let look = l.borrow();
        look.project.channels.get(index(i)).map_or(0.0, |c| match what {
            "volume" => CHANNEL_VOLUME.to_unit(c.volume) as f64,
            "pan" => PAN.to_unit(c.pan) as f64,
            "mute" => c.mute as u8 as f64,
            "solo" => c.solo as u8 as f64,
            _ => 0.0,
        })
    });
}

fn register_doing(engine: &mut Engine, deeds: &Shared<Vec<Deed>>) {
    let list = deeds.clone();
    let act = move |deed: Deed| {
        let mut list = list.borrow_mut();
        if list.len() < MOST_DEEDS {
            list.push(deed);
        }
    };
    let byte = |value: i64| value.clamp(0, 255) as u8;
    let a = act.clone();
    engine.register_fn("run", move |id: &str| a(Deed::Run(id.into())));
    let a = act.clone();
    engine.register_fn("send", move |status: i64, first: i64, second: i64| {
        let data = [byte(status), byte(first).min(127), byte(second).min(127)];
        let length = if matches!(data[0] & 0xf0, 0xc0 | 0xd0) { 2 } else { 3 };
        a(Deed::Send(data[..length].to_vec()));
    });
    let a = act.clone();
    engine.register_fn("send", move |bytes: Array| a(Deed::Send(bytes.iter().map(|b| byte(b.as_int().unwrap_or(0))).collect())));
    let a = act.clone();
    engine.register_fn("set", move |what: &str, value: Dynamic| a(Deed::Set(what.into(), number(&value))));
    let a = act.clone();
    engine.register_fn("set_track", move |i: i64, what: &str, value: Dynamic| a(Deed::Track(index(i), what.into(), number(&value))));
    let a = act.clone();
    engine.register_fn("set_channel", move |i: i64, what: &str, value: Dynamic| a(Deed::Channel(index(i), what.into(), number(&value))));
    let a = act.clone();
    engine.register_fn("set_step", move |channel: i64, step: i64, on: bool| a(Deed::Step(index(channel), index(step), on)));
    for (name, what) in [("select_track", "track"), ("select_channel", "channel"), ("select_pattern", "pattern")] {
        let a = act.clone();
        engine.register_fn(name, move |i: i64| a(Deed::Choose(what, index(i))));
    }
}

impl Script {
    pub fn new(name: &str, code: &str, look: Look) -> Self {
        let mut engine = Engine::new();
        engine.set_module_resolver(DummyModuleResolver::new());
        engine.set_max_operations(WORK).set_max_call_levels(32).set_max_expr_depths(64, 64);
        engine.set_max_array_size(10_000).set_max_map_size(10_000).set_max_string_size(10_000);
        let printed: Shared<String> = Rc::default();
        let paper = printed.clone();
        let print = move |text: &str| {
            let mut paper = paper.borrow_mut();
            paper.push_str(text);
            paper.push('\n');
            let extra = paper.len().saturating_sub(MOST_TEXT);
            let cut = (extra..paper.len()).find(|i| paper.is_char_boundary(*i)).unwrap_or(0);
            paper.drain(..cut);
        };
        let debug = print.clone();
        engine.on_print(print).on_debug(move |text, _, _| debug(text));
        let (look, deeds) = (Rc::new(RefCell::new(look)), Shared::<Vec<Deed>>::default());
        register_reading(&mut engine, &look);
        register_doing(&mut engine, &deeds);
        let (ast, error) = match engine.compile(code) {
            Ok(ast) => (ast, None),
            Err(e) => (AST::empty(), Some(e.to_string())),
        };
        let mut script = Self { name: name.into(), error, printed, engine, ast, state: Map::new().into(), deeds, look };
        script.call("start", 0, ());
        script
    }

    fn call(&mut self, name: &str, count: usize, values: impl FuncArgs) {
        let is_known = self.ast.iter_functions().any(|f| f.name == name && f.params.len() == count);
        if self.error.is_some() || !is_known {
            return;
        }
        let options = CallFnOptions::new().bind_this_ptr(&mut self.state);
        let done = self.engine.call_fn_with_options::<Dynamic>(options, &mut Scope::new(), &self.ast, name, values);
        self.error = done.err().map(|e| e.to_string());
    }

    pub fn midi(&mut self, message: &[u8]) {
        let at = |i: usize| message.get(i).copied().unwrap_or(0) as i64;
        if message.len() <= 3 {
            self.call("midi", 3, (at(0), at(1), at(2)));
        } else {
            self.call("sysex", 1, (message.iter().map(|b| Dynamic::from(*b as i64)).collect::<Array>(),));
        }
    }

    pub fn refresh(&mut self, look: Look) {
        *self.look.borrow_mut() = look;
        self.call("refresh", 0, ());
    }

    pub fn stop(&mut self) {
        self.call("stop", 0, ());
    }

    pub fn deeds(&mut self) -> Vec<Deed> {
        std::mem::take(&mut self.deeds.borrow_mut())
    }
}

impl App {
    pub fn controllers_folder(&self) -> PathBuf {
        self.own.as_ref().map_or_else(crate::settings::controllers_dir, |own| own.join("controllers"))
    }

    pub fn own_controllers(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.controllers_folder()).into_iter().flatten().flatten().map(|f| f.path());
        let scripts = files.filter(|p| p.extension().is_some_and(|e| e == EXTENSION));
        let mut names: Vec<String> = scripts.filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).collect();
        names.sort_by_key(|n| n.to_lowercase());
        names
    }

    pub fn surface_look(&self) -> Look {
        let project = self.history.project().clone();
        let place = |at: Option<usize>| at.unwrap_or(0);
        let value = |id: &str| {
            let param = params::get(&project, &self.controller.plugins, &self.global_target(id)?)?;
            Some(param.spec.to_unit(param.value) as f64)
        };
        let level = |id| self.level(MeterKey::Track(id));
        Look {
            playing: self.is_playing(),
            recording: self.record,
            in_song: self.song_mode,
            beat: self.tick() / project.meter.ticks_per_beat() as f64,
            step: self.pattern_tick().filter(|_| self.is_playing()).map_or(-1, |t| (t / TICKS_PER_STEP as f64) as i64),
            levels: project.tracks.iter().map(|t| level(t.id).0.max(level(t.id).1).min(1.0)).collect(),
            chosen: [
                place(project.tracks.iter().position(|t| t.id == self.track)),
                place(project.channels.iter().position(|c| Some(c.id) == self.channel)),
                place(project.patterns.iter().position(|p| p.id == self.pattern)),
            ],
            globals: GLOBALS.iter().filter_map(|g| Some((g.0, value(g.0)?))).collect(),
            project,
        }
    }

    pub fn leave_surface(&mut self) {
        if let Some(mut old) = self.surface.take() {
            old.stop();
            self.send_to_surface(old.deeds());
            std::thread::sleep(LAST_WORDS);
        }
    }

    pub fn load_surface(&mut self) {
        self.leave_surface();
        let name = self.settings.controller_script.clone();
        if name.is_empty() {
            return;
        }
        let own = std::fs::read_to_string(self.controllers_folder().join(format!("{name}.{EXTENSION}")));
        let supplied = || BUILT_IN.iter().find(|b| b.0 == name).map(|b| b.1.to_string());
        match own.or_else(|e| supplied().ok_or(e)) {
            Ok(code) => self.surface = Some(Script::new(&name, &code, self.surface_look())),
            Err(e) => self.error(format!("The controller script {name} could not be read: {e}")),
        }
    }

    fn send_to_surface(&mut self, deeds: Vec<Deed>) {
        let Some(surface) = self.device.surface() else { return };
        for deed in deeds {
            if let Deed::Send(bytes) = deed
                && let Some(packet) = Packet::new(&bytes)
            {
                surface.send(packet);
            }
        }
    }

    pub fn follow_surface(&mut self) -> Vec<Task<Message>> {
        let heard = self.device.surface().map(|s| s.heard()).unwrap_or_default();
        self.hear_surface(heard.iter().map(|p| p.bytes().to_vec()).collect())
    }

    pub fn hear_surface(&mut self, heard: Vec<Vec<u8>>) -> Vec<Task<Message>> {
        if self.surface.as_ref().is_none_or(|s| s.error.is_some()) {
            return Vec::new();
        }
        let look = self.surface_look();
        let Some(script) = &mut self.surface else { return Vec::new() };
        *script.look.borrow_mut() = look.clone();
        heard.iter().for_each(|message| script.midi(message));
        script.refresh(look);
        let (deeds, error) = (script.deeds(), script.error.clone().map(|e| (script.name.clone(), e)));
        if let Some((name, error)) = error {
            self.error(format!("The controller script {name} was stopped: {error}"));
        }
        self.do_deeds(deeds)
    }

    fn do_deeds(&mut self, deeds: Vec<Deed>) -> Vec<Task<Message>> {
        let mut sent = Vec::new();
        let mut tasks = Vec::new();
        for deed in deeds {
            if matches!(deed, Deed::Send(_)) {
                sent.push(deed);
                continue;
            }
            let messages = self.meaning(deed);
            tasks.extend(messages.into_iter().map(|message| self.update(message)));
        }
        self.send_to_surface(sent);
        tasks
    }

    fn meaning(&mut self, deed: Deed) -> Vec<Message> {
        let project = self.project();
        let one = |message: Option<Message>| message.into_iter().collect();
        match deed {
            Deed::Send(_) => Vec::new(),
            Deed::Run(id) => one(self.run(&id)),
            Deed::Set(id, value) => {
                if let Some(target) = self.global_target(&id) {
                    self.turn(target, value as f32);
                }
                Vec::new()
            }
            Deed::Track(i, what, value) => {
                let Some(track) = project.tracks.get(i) else { return Vec::new() };
                let (id, on) = (track.id, value >= 0.5);
                match what.as_str() {
                    "mute" => one((track.mute != on).then_some(Message::MuteTrack(id))),
                    "solo" => one((track.solo != on).then_some(Message::SoloTrack(id))),
                    "volume" | "pan" => {
                        self.turn(params::track(id, &what), value as f32);
                        Vec::new()
                    }
                    _ => Vec::new(),
                }
            }
            Deed::Channel(i, what, value) => {
                let Some(channel) = project.channels.get(i) else { return Vec::new() };
                let (id, on) = (channel.id, value >= 0.5);
                match what.as_str() {
                    "mute" => one((channel.mute != on).then_some(Message::MuteChannel(id))),
                    "solo" => one((channel.solo != on).then_some(Message::SoloChannel(id))),
                    "volume" | "pan" => {
                        self.turn(params::channel_mix(id, &what), value as f32);
                        Vec::new()
                    }
                    _ => Vec::new(),
                }
            }
            Deed::Step(i, step, on) => {
                let channel = project.channels.get(i).filter(|_| step < MAX_STEPS);
                channel.map(|c| vec![Message::Step(c.id, step, on), Message::StepsDone]).unwrap_or_default()
            }
            Deed::Choose("track", i) => one(project.tracks.get(i).map(|t| Message::Track(t.id))),
            Deed::Choose("channel", i) => one(project.channels.get(i).map(|c| Message::Channel(c.id))),
            Deed::Choose(_, i) => one(project.patterns.get(i).map(|p| Message::Pattern(p.id))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look() -> Look {
        let project = Arc::new(Project::starter());
        Look {
            playing: true,
            recording: false,
            in_song: false,
            beat: 1.5,
            step: 6,
            levels: vec![0.5; project.tracks.len()],
            chosen: [0; 3],
            globals: BTreeMap::from([("tempo", 0.25)]),
            project,
        }
    }

    #[test]
    fn a_script_hears_remembers_and_answers() {
        let code = "fn start() { this.count = 0; send([0xF0, 0, 1, 0xF7]); }
            fn midi(status, a, b) { this.count += 1; set_track(a, \"volume\", b / 127.0); send(status, a, this.count); }
            fn refresh() { if is_playing() { send(0xC0, step(), 0); } set(\"tempo\", get(\"tempo\") * 2); }
            fn stop() { run(\"stop\"); }";
        let mut script = Script::new("Test", code, look());
        assert_eq!(script.deeds(), [Deed::Send(vec![0xf0, 0, 1, 0xf7])]);
        script.midi(&[0xb0, 1, 127]);
        script.midi(&[0xb0, 2, 0]);
        let volume = |track, value| Deed::Track(track, "volume".into(), value);
        assert_eq!(script.deeds(), [volume(1, 1.0), Deed::Send(vec![0xb0, 1, 1]), volume(2, 0.0), Deed::Send(vec![0xb0, 2, 2])]);
        script.refresh(look());
        script.stop();
        assert_eq!(script.deeds(), [Deed::Send(vec![0xc0, 6]), Deed::Set("tempo".into(), 0.5), Deed::Run("stop".into())]);
        assert_eq!(script.error, None);
    }

    #[test]
    fn a_script_with_a_mistake_is_stopped() {
        for code in ["fn midi(", "fn midi(a, b, c) { loop { } }", "fn midi(a, b, c) { nothing(); }", "fn start() { this.x.y.z = 1; }"] {
            let mut script = Script::new("Test", code, look());
            script.midi(&[0x90, 1, 1]);
            assert!(script.error.is_some(), "{code}");
            script.deeds();
            script.refresh(look());
            assert!(script.deeds().is_empty());
        }
        let mut quiet = Script::new("Test", "fn other() { }", look());
        quiet.midi(&[0x90, 1, 1]);
        assert_eq!(quiet.error, None);
    }

    #[test]
    fn the_supplied_scripts_work() {
        let mut grid = Script::new("Grid", BUILT_IN[1].1, look());
        grid.refresh(look());
        let first = grid.deeds();
        assert_eq!((grid.error.clone(), first.len()), (None, 3 + 64 + 8));
        assert!(first.contains(&Deed::Send(vec![0x90, 87, 3])), "the playhead: {first:?}");
        grid.refresh(look());
        assert!(grid.deeds().is_empty(), "only changes are sent");
        grid.midi(&[0x90, 71, 100]);
        assert_eq!(grid.deeds(), [Deed::Step(1, 0, true)]);
        let mut faders = Script::new("Faders", BUILT_IN[0].1, look());
        for message in [[0xb0, 3, 127], [0xb0, 17, 0], [0xb0, 41, 127], [0xb0, 41, 0]] {
            faders.midi(&message);
        }
        faders.refresh(look());
        assert_eq!(faders.error, None);
        let wanted = [
            Deed::Track(3, "volume".into(), 1.0),
            Deed::Track(1, "pan".into(), 0.0),
            Deed::Run("start".into()),
            Deed::Send(vec![0xb0, 41, 127]),
            Deed::Send(vec![0xb0, 45, 0]),
        ];
        let found = faders.deeds();
        assert!(wanted.iter().all(|w| found.contains(w)), "{found:?}");
    }

    fn supplied(name: &str) -> Script {
        let code = BUILT_IN.iter().find(|b| b.0 == name).unwrap().1;
        let mut look = look();
        look.playing = false;
        look.step = -1;
        Script::new(name, code, look)
    }

    fn sent(script: &mut Script) -> Vec<Vec<u8>> {
        assert_eq!(script.error, None);
        let deeds = script.deeds();
        deeds.into_iter().filter_map(|d| if let Deed::Send(bytes) = d { Some(bytes) } else { None }).collect()
    }

    #[test]
    fn the_step_grid_speaks_as_the_launchpad_manuals_say() {
        let mut script = supplied("Step grid");
        let mode = |model: u8, on: u8| vec![0xf0, 0x00, 0x20, 0x29, 0x02, model, 0x0e, on, 0xf7];
        assert_eq!(sent(&mut script), [mode(12, 1), mode(13, 1), mode(14, 1)]);
        for (message, wanted) in [
            ([0x90, 81, 100], Some(Deed::Step(0, 0, false))),
            ([0x90, 72, 100], Some(Deed::Step(1, 1, true))),
            ([0x90, 72, 0], None),
            ([0xa0, 72, 90], None),
            ([0xb0, 89, 127], Some(Deed::Run("play".into()))),
            ([0xb0, 19, 127], Some(Deed::Run("play".into()))),
            ([0xb0, 19, 0], None),
            ([0xb0, 99, 127], None),
        ] {
            script.midi(&message);
            let had = script.look.borrow().project.patterns[0].notes_of(script.look.borrow().project.channels[0].id).iter().any(|n| n.step_index() == 0);
            let wanted = wanted.map(|w| if let Deed::Step(0, 0, _) = w { Deed::Step(0, 0, !had) } else { w });
            assert_eq!(script.deeds(), wanted.into_iter().collect::<Vec<_>>(), "{message:?}");
        }
        script.midi(&[0xb0, 94, 127]);
        script.midi(&[0x90, 81, 100]);
        assert!(matches!(script.deeds()[..], [Deed::Step(0, 8, _)]));
        script.refresh(look());
        let lights = sent(&mut script);
        assert!(lights.contains(&vec![0x90, 89, 21]) && lights.iter().all(|l| l.len() == 3 && l[0] == 0x90 && (11..=89).contains(&l[1])));
        script.stop();
        let last = sent(&mut script);
        assert_eq!(last[last.len() - 3..], [mode(12, 0), mode(13, 0), mode(14, 0)]);
    }

    #[test]
    fn the_eight_faders_speak_as_the_korg_manual_says() {
        let mut script = supplied("Eight faders");
        let native = |on: u8| vec![0xf0, 0x42, 0x40, 0x00, 0x01, 0x13, 0x00, 0x00, 0x00, on, 0xf7];
        assert_eq!(sent(&mut script), [native(1)]);
        for (message, wanted) in [
            ([0xbf, 0x02, 127], Some(Deed::Track(2, "volume".into(), 1.0))),
            ([0xbf, 0x11, 0], Some(Deed::Track(1, "pan".into(), 0.0))),
            ([0xbf, 0x21, 127], Some(Deed::Track(1, "solo".into(), 1.0))),
            ([0xbf, 0x31, 127], Some(Deed::Track(1, "mute".into(), 1.0))),
            ([0xbf, 0x31, 0], None),
            ([0xbf, 0x42, 127], Some(Deed::Choose("track", 2))),
            ([0xbf, 0x29, 127], Some(Deed::Run("start".into()))),
            ([0xbf, 0x2a, 127], Some(Deed::Run("stop".into()))),
            ([0xbf, 0x2d, 127], Some(Deed::Run("record".into()))),
        ] {
            script.midi(&message);
            assert_eq!(script.deeds(), wanted.into_iter().collect::<Vec<_>>(), "{message:?}");
        }
        script.refresh(look());
        let lights = sent(&mut script);
        assert!(lights.contains(&vec![0xbf, 0x29, 127]) && lights.contains(&vec![0xbf, 0x40, 127]));
        script.refresh(look());
        assert!(sent(&mut script).is_empty(), "only changes are sent");
        script.stop();
        let last = sent(&mut script);
        assert!(last.contains(&vec![0xbf, 0x29, 0]) && last.last() == Some(&native(0)));
    }
}
