use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

pub use chain::ChainPlugin;
pub use bay_files::{BayPreset, bay_folder, bay_plugin_folders, bay_presets};
use zest_host_ipc::CatalogEntry;
pub use zestbay_ctl::ActionDef;
use zestbay_ctl::ext::{MenuItem, PROTOCOL};
use zestbay_ctl::{Request, Response, Switch, WindowAction, call, is_running, resolve_socket};

mod bay_files;
mod chain;

pub const HOST_PROGRAM: &str = "zeststepper-plugin-host";
pub const HOST_ENV: &str = "ZESTSTEPPER_PLUGIN_HOST";
const CALL_WAIT: Duration = Duration::from_secs(2);
const LOOK_EVERY: Duration = Duration::from_secs(3);
const MENU: usize = 8;

pub fn host_program() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(HOST_ENV).map(PathBuf::from) {
        return path.is_file().then_some(path);
    }
    let own = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok());
    let folder = own.as_ref().and_then(|p| p.parent()).map(PathBuf::from).unwrap_or_default();
    let places =
        [folder.clone(), folder.join("../lib/zeststepper"), folder.join(".."), "/usr/lib/zeststepper".into()];
    places.into_iter().map(|p| p.join(HOST_PROGRAM)).find(|p| p.is_file())
}

pub fn is_zestkeys(entry: &CatalogEntry) -> bool {
    let uri = entry.key.uri.to_lowercase();
    uri.contains("zestkeys") || entry.library_path.to_lowercase().contains("zestkeys")
}

pub fn without_duplicates(mut entries: Vec<CatalogEntry>) -> Vec<CatalogEntry> {
    const BEST_FIRST: [&str; 5] = ["CLAP", "VST3", "LV2", "VST2", "LADSPA"];
    let rank = |e: &CatalogEntry| BEST_FIRST.iter().position(|f| *f == e.key.format).unwrap_or(BEST_FIRST.len());
    let key = |e: &CatalogEntry| (e.name.to_lowercase(), e.author.clone().unwrap_or_default().to_lowercase());
    entries.sort_by_cached_key(|e| (key(e), rank(e)));
    entries.dedup_by(|b, a| is_zestkeys(a) && key(a) == key(b));
    entries
}

#[derive(Debug, Clone, PartialEq)]
pub enum BayEvent {
    Running(bool),
    Failed(String),
    Action(String),
    Sessions { current: Option<String>, names: Vec<String> },
    Moved { ticket: u64, names: Result<Vec<String>, String> },
}

#[derive(Debug, Clone, PartialEq)]
pub enum BayCommand {
    Tempo { bpm: f64, beats: u32, unit: u32 },
    FollowTransport(bool),
    ShowWindow,
    Sessions,
    SwitchSession(String),
    Chain { ticket: u64, plugins: Vec<ChainPlugin> },
    Connect { from: String, to: String },
    Disconnect { from: String, to: String },
}

fn serve(socket: &Path, actions: &[ActionDef], events: &Sender<BayEvent>, notify: &impl Fn()) -> std::io::Result<()> {
    let stream = UnixStream::connect(socket)?;
    let item = |a: &ActionDef| MenuItem { id: a.id.clone(), label: a.label.clone(), enabled: true, ..MenuItem::default() };
    let offers = [
        Request::Hello { extension: "zeststepper".into(), protocol: PROTOCOL },
        Request::ExtensionActions { actions: actions.to_vec() },
        Request::ExtensionMenu { items: actions.iter().take(MENU).map(item).collect(), inline: false },
    ];
    let mut lines = BufReader::new(&stream).lines();
    for offer in offers {
        let mut line = serde_json::to_string(&offer)?;
        line.push('\n');
        (&stream).write_all(line.as_bytes())?;
        let answer: Response = serde_json::from_str(&lines.next().ok_or(ErrorKind::UnexpectedEof)??)?;
        if !answer.ok {
            return Err(std::io::Error::new(ErrorKind::InvalidData, answer.error.unwrap_or_default()));
        }
    }
    for line in lines {
        let event: serde_json::Value = serde_json::from_str(&line?)?;
        let id = event.get("action").or(event.get("item")).and_then(|id| id.as_str());
        let is_ours = matches!(event["event"].as_str(), Some("action" | "menu-item"));
        if let Some(id) = id.filter(|_| is_ours) {
            if events.send(BayEvent::Action(id.into())).is_err() {
                return Ok(());
            }
            notify();
        }
    }
    Ok(())
}

pub struct ZestBay {
    socket: PathBuf,
    sender: Sender<BayEvent>,
    commands: Sender<BayCommand>,
    pub events: Receiver<BayEvent>,
}

fn request(command: BayCommand) -> Option<Request> {
    Some(match command {
        BayCommand::Tempo { bpm, beats, unit } => {
            Request::Tempo { bpm: Some(format!("{bpm:.3}")), signature: Some(format!("{beats}/{unit}")), follow: None, tap: false }
        }
        BayCommand::FollowTransport(on) => Request::Tempo {
            bpm: None,
            signature: None,
            follow: Some(if on { Switch::On } else { Switch::Off }),
            tap: false,
        },
        BayCommand::ShowWindow => Request::Window { action: WindowAction::Show },
        BayCommand::Connect { from, to } => Request::Connect { output: from, input: to },
        BayCommand::Disconnect { from, to } => Request::Disconnect { from, to: Some(to) },
        BayCommand::SwitchSession(name) => Request::SessionSwitch { name },
        BayCommand::Sessions | BayCommand::Chain { .. } => return None,
    })
}

fn sessions(socket: &Path) -> Result<BayEvent, String> {
    let data = ask(socket, &Request::Sessions)?;
    let text = |v: &serde_json::Value| v.as_str().map(String::from);
    let names = data["sessions"].as_array().into_iter().flatten().filter_map(text).collect();
    Ok(BayEvent::Sessions { current: text(&data["current"]), names })
}

fn carry_out(socket: &Path, command: BayCommand) -> Option<BayEvent> {
    match command {
        BayCommand::Sessions => Some(sessions(socket).unwrap_or_else(BayEvent::Failed)),
        BayCommand::Chain { ticket, plugins } => Some(BayEvent::Moved { ticket, names: chain::build(socket, &plugins) }),
        other => ask(socket, &request(other)?).err().map(BayEvent::Failed),
    }
}

fn without_old_tempos(mut commands: Vec<BayCommand>) -> Vec<BayCommand> {
    let is_tempo = |c: &BayCommand| matches!(c, BayCommand::Tempo { .. });
    let last = commands.iter().rposition(is_tempo);
    let mut at = 0;
    commands.retain(|c| {
        at += 1;
        !is_tempo(c) || Some(at - 1) == last
    });
    commands
}

fn ask(socket: &Path, request: &Request) -> Result<serde_json::Value, String> {
    match call(socket, request, CALL_WAIT) {
        Ok(response) if response.ok => Ok(response.data),
        Ok(response) => Err(response.error.unwrap_or_else(|| "ZestBay refused the request".into())),
        Err(e) => Err(e.to_string()),
    }
}

impl ZestBay {
    pub fn watch(notify: impl Fn() + Send + 'static) -> Self {
        Self::watch_socket(resolve_socket(None, None), LOOK_EVERY, notify)
    }

    pub fn watch_socket(socket: PathBuf, every: Duration, notify: impl Fn() + Send + 'static) -> Self {
        let (commands, command_rx) = channel::<BayCommand>();
        let (event_tx, events) = channel();
        let (sender, path) = (event_tx.clone(), socket.clone());
        std::thread::spawn(move || {
            let mut known = None;
            loop {
                let running = is_running(&socket);
                if known != Some(running) {
                    known = Some(running);
                    if event_tx.send(BayEvent::Running(running)).is_err() {
                        return;
                    }
                    notify();
                }
                match command_rx.recv_timeout(every) {
                    Ok(first) => {
                        let waiting: Vec<BayCommand> = std::iter::once(first).chain(command_rx.try_iter()).collect();
                        for command in without_old_tempos(waiting) {
                            if known == Some(true)
                                && let Some(event) = carry_out(&socket, command)
                            {
                                let _ = event_tx.send(event);
                                notify();
                            }
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Self { socket: path, sender, commands, events }
    }

    pub fn offer(&self, actions: Vec<ActionDef>, notify: impl Fn() + Send + 'static) {
        let (socket, events) = (self.socket.clone(), self.sender.clone());
        std::thread::spawn(move || {
            loop {
                if let Err(e) = serve(&socket, &actions, &events, &notify)
                    && e.kind() == ErrorKind::InvalidData
                {
                    log::info!("ZestBay does not take actions: {e}");
                    return;
                }
                std::thread::sleep(LOOK_EVERY);
            }
        });
    }

    pub fn send(&self, command: BayCommand) {
        let _ = self.commands.send(command);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use zest_host_ipc::PluginKey;

    use super::*;

    fn entry(name: &str, format: &str, uri: &str) -> CatalogEntry {
        CatalogEntry {
            key: PluginKey { format: format.into(), uri: uri.into() },
            name: name.into(),
            author: Some("Zest".into()),
            category: "Instrument".into(),
            audio_inputs: 0,
            audio_outputs: 2,
            midi_input: true,
            has_ui: true,
            library_path: String::new(),
            info: serde_json::Value::Null,
        }
    }

    #[test]
    fn an_instrument_installed_in_two_formats_is_listed_once() {
        let list = without_duplicates(vec![
            entry("Piano", "VST3", "ZestKeys-1"),
            entry("Piano", "CLAP", "zestkeys.piano"),
            entry("Other", "VST3", "other"),
            entry("Other", "CLAP", "other"),
        ]);
        let found: Vec<_> = list.iter().map(|e| (e.name.as_str(), e.key.format.as_str())).collect();
        assert_eq!(found, [("Other", "CLAP"), ("Other", "VST3"), ("Piano", "CLAP")]);
    }

    #[test]
    fn only_old_tempos_are_left_out() {
        let tempo = |bpm| BayCommand::Tempo { bpm, beats: 4, unit: 4 };
        let connect = |to: &str| BayCommand::Connect { from: "a".into(), to: to.into() };
        let waiting = vec![tempo(100.0), connect("b"), tempo(110.0), connect("c"), connect("d"), BayCommand::ShowWindow];
        let left = without_old_tempos(waiting);
        assert_eq!(left, [connect("b"), tempo(110.0), connect("c"), connect("d"), BayCommand::ShowWindow]);
    }

    #[test]
    fn actions_are_offered_and_come_back() {
        let socket = std::env::temp_dir().join(format!("zeststepper-offer-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let (seen_tx, seen) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                for line in BufReader::new(&stream).lines().map_while(Result::ok) {
                    let _ = (&stream).write_all(b"{\"ok\":true}\n");
                    if line.contains("extension-menu") {
                        let _ = (&stream).write_all(b"{\"event\":\"node-added\"}\n{\"event\":\"action\",\"action\":\"play\"}\n");
                    }
                    let _ = seen_tx.send(line);
                }
            }
        });
        let bay = ZestBay::watch_socket(socket.clone(), Duration::from_secs(60), || {});
        bay.offer(vec![ActionDef { id: "play".into(), label: "Play and stop".into() }], || {});
        let wait = Duration::from_secs(5);
        let action = std::iter::from_fn(|| bay.events.recv_timeout(wait).ok()).find_map(|e| match e {
            BayEvent::Action(id) => Some(id),
            _ => None,
        });
        assert_eq!(action.as_deref(), Some("play"));
        let lines: Vec<String> = seen.try_iter().filter(|l| !l.contains("ping")).collect();
        assert!(lines[0].contains("hello") && lines[0].contains("zeststepper"), "{lines:?}");
        assert!(lines[1].contains("Play and stop"), "{lines:?}");
        std::fs::remove_file(socket).unwrap();
    }

    #[test]
    fn zestbay_is_noticed_and_told_the_tempo() {
        let socket = std::env::temp_dir().join(format!("zeststepper-link-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let bay = ZestBay::watch_socket(socket.clone(), Duration::from_millis(20), || {});
        let wait = Duration::from_secs(5);
        assert_eq!(bay.events.recv_timeout(wait), Ok(BayEvent::Running(false)));
        let listener = UnixListener::bind(&socket).unwrap();
        let (seen_tx, seen) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                if BufReader::new(&stream).read_line(&mut line).unwrap_or(0) == 0 {
                    continue;
                }
                let _ = (&stream).write_all(b"{\"ok\":true}\n");
                if !line.contains("ping") {
                    let _ = seen_tx.send(line);
                }
            }
        });
        assert_eq!(bay.events.recv_timeout(wait), Ok(BayEvent::Running(true)));
        bay.send(BayCommand::Tempo { bpm: 128.0, beats: 3, unit: 4 });
        let line = seen.recv_timeout(wait).unwrap();
        let request: Request = serde_json::from_str(&line).unwrap();
        let expected =
            Request::Tempo { bpm: Some("128.000".into()), signature: Some("3/4".into()), follow: None, tap: false };
        assert_eq!(request, expected);
        std::fs::remove_file(socket).unwrap();
    }
}
