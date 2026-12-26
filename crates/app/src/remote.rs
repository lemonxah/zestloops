use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use crate::keys::COMMANDS;

const WAIT: Duration = Duration::from_secs(2);
pub const EXTRA: &[(&str, &str)] = &[("start", "Start playing"), ("stop", "Stop playing")];

pub fn commands() -> impl Iterator<Item = (&'static str, &'static str)> {
    EXTRA.iter().copied().chain(COMMANDS.iter().map(|c| (c.id, c.name)))
}

pub fn socket() -> PathBuf {
    let folder = std::env::var_os("XDG_RUNTIME_DIR").filter(|f| !f.is_empty()).map(PathBuf::from);
    folder.unwrap_or_else(std::env::temp_dir).join("zeststepper.sock")
}

pub fn listen(path: &Path) -> Option<Receiver<String>> {
    if UnixStream::connect(path).is_ok() {
        log::info!("Another ZestStepper answers remote commands");
        return None;
    }
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path).inspect_err(|e| log::warn!("No remote commands: {e}")).ok()?;
    let (sender, wanted) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(WAIT));
            let mut line = String::new();
            if BufReader::new(&stream).read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let id = line.trim();
            let is_known = commands().any(|c| c.0 == id);
            if is_known && sender.send(id.to_string()).is_err() {
                return;
            }
            let answer = if is_known { "ok".to_string() } else { format!("There is no command {id}") };
            let _ = writeln!(&stream, "{answer}");
        }
    });
    Some(wanted)
}

pub fn ask(path: &Path, command: &str) -> Result<(), String> {
    let stream = UnixStream::connect(path).map_err(|_| "ZestStepper is not running".to_string())?;
    let _ = stream.set_read_timeout(Some(WAIT));
    writeln!(&stream, "{command}").map_err(|e| e.to_string())?;
    let mut answer = String::new();
    BufReader::new(&stream).read_line(&mut answer).map_err(|e| e.to_string())?;
    match answer.trim() {
        "ok" => Ok(()),
        "" => Err("ZestStepper gave no answer".into()),
        other => Err(other.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_commands_arrive_and_others_are_refused() {
        let path = std::env::temp_dir().join(format!("zeststepper-remote-{}.sock", std::process::id()));
        assert_eq!(ask(&path, "play"), Err("ZestStepper is not running".into()));
        let wanted = listen(&path).unwrap();
        assert!(listen(&path).is_none());
        assert_eq!(ask(&path, "next_pattern"), Ok(()));
        assert_eq!(wanted.recv_timeout(WAIT).as_deref(), Ok("next_pattern"));
        assert_eq!(ask(&path, "explode"), Err("There is no command explode".into()));
        std::fs::remove_file(path).unwrap();
    }
}
