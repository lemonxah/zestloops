use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{self, Key, Modifiers};
use iced::{Event, Task, event, window};
use zeststepper_model::note_tools::NoteTool;

use crate::dialogs::Dialog;
use crate::app::{App, Focus};
use crate::message::{Dock, Message, Naming, NotesAct, PatchAct, Popup, SongAct};

pub fn listen(event: Event, status: event::Status, id: window::Id) -> Option<Message> {
    match event {
        Event::Window(window::Event::Resized(size)) => Some(Message::Resized(id, size)),
        Event::Window(window::Event::Opened { size, .. }) => Some(Message::Resized(id, size)),
        Event::Window(window::Event::Focused) => Some(Message::InWindow(id, Box::new(Message::Nothing))),
        Event::Window(window::Event::FileDropped(path)) => Some(Message::Dropped(path)),
        Event::Window(window::Event::CloseRequested) => Some(Message::CloseRequested(id)),
        Event::Keyboard(event @ keyboard::Event::KeyReleased { .. }) => Some(Message::Key(event)),
        Event::Keyboard(event @ keyboard::Event::KeyPressed { .. }) if status == event::Status::Ignored => {
            Some(Message::Key(event))
        }
        _ => None,
    }
}

const LOWER: [Code; 17] = [
    Code::KeyZ,
    Code::KeyS,
    Code::KeyX,
    Code::KeyD,
    Code::KeyC,
    Code::KeyV,
    Code::KeyG,
    Code::KeyB,
    Code::KeyH,
    Code::KeyN,
    Code::KeyJ,
    Code::KeyM,
    Code::Comma,
    Code::KeyL,
    Code::Period,
    Code::Semicolon,
    Code::Slash,
];

const UPPER: [Code; 17] = [
    Code::KeyQ,
    Code::Digit2,
    Code::KeyW,
    Code::Digit3,
    Code::KeyE,
    Code::KeyR,
    Code::Digit5,
    Code::KeyT,
    Code::Digit6,
    Code::KeyY,
    Code::Digit7,
    Code::KeyU,
    Code::KeyI,
    Code::Digit9,
    Code::KeyO,
    Code::Digit0,
    Code::KeyP,
];

pub fn piano_key(code: Code, octave: i32) -> Option<u8> {
    let find = |row: &[Code], base: i32| row.iter().position(|c| *c == code).map(|i| base + i as i32);
    let key = find(&LOWER, 48).or_else(|| find(&UPPER, 60))? + octave * 12;
    (0..128).contains(&key).then_some(key as u8)
}

#[derive(Debug)]
pub struct Command {
    pub id: &'static str,
    pub name: &'static str,
    pub keys: &'static [&'static str],
}

const fn command(id: &'static str, name: &'static str, keys: &'static [&'static str]) -> Command {
    Command { id, name, keys }
}

pub const COMMANDS: &[Command] = &[
    command("play", "Play and stop", &["Space"]),
    command("record", "Arm recording", &["Ctrl+R"]),
    command("metronome", "Metronome", &["Ctrl+M"]),
    command("tap", "Tap the tempo", &["Ctrl+T"]),
    command("played", "Write what was just played into a new pattern", &["Ctrl+L"]),
    command("marker", "Add a marker at the playhead", &["Ctrl+K"]),
    command("mode", "Switch between pattern and song", &["Shift+L"]),
    command("rename_pattern", "Name and colour the pattern. Again for another colour", &["F2"]),
    command("new_pattern", "Next empty pattern, and name it", &["F4"]),
    command("empty_pattern", "Next empty pattern", &["Ctrl+F4"]),
    command("first_empty", "First empty pattern", &["Shift+F4"]),
    command("insert_pattern", "Insert an empty pattern before this one", &["Ctrl+Shift+Insert"]),
    command("copy_pattern", "Copy the pattern", &["Ctrl+Shift+C"]),
    command("remove_pattern", "Remove the pattern", &["Ctrl+Shift+Delete"]),
    command("pattern_up", "Move the pattern up in the list", &["Ctrl+Shift+Up"]),
    command("pattern_down", "Move the pattern down in the list", &["Ctrl+Shift+Down"]),
    command("show_pattern", "Show the pattern in the browser", &["Ctrl+Shift+P"]),
    command("unique", "Give the selected clips their own pattern", &["Ctrl+Shift+V"]),
    command("rack", "Rack", &["F5"]),
    command("notes", "Notes", &["F6"]),
    command("mixer", "Mixer", &["F7"]),
    command("device", "Device", &["F8"]),
    command("browser", "Show or hide the browser", &["F9"]),
    command("motion", "Modulators and pattern automation", &["F10"]),
    command("analysis", "Spectrum, loudness and tuner", &["F11"]),
    command("last_pattern", "Previous pattern", &["Ctrl+Up", "NumpadSubtract"]),
    command("next_pattern", "Next pattern", &["Ctrl+Down", "NumpadAdd"]),
    command("undo", "Undo", &["Ctrl+Z"]),
    command("redo", "Redo", &["Ctrl+Y", "Ctrl+Shift+Z"]),
    command("new", "New project", &["Ctrl+N"]),
    command("open", "Open a project", &["Ctrl+O"]),
    command("save", "Save", &["Ctrl+S"]),
    command("save_as", "Save as", &["Ctrl+Shift+S"]),
    command("export", "Export", &["Ctrl+E"]),
    command("settings", "Settings", &["Ctrl+Comma"]),
    command("keys", "Keys", &["F1"]),
    command("select_all", "Select all", &["Ctrl+A"]),
    command("cut", "Cut the selected notes", &["Ctrl+X"]),
    command("copy", "Copy the selected notes", &["Ctrl+C"]),
    command("paste", "Paste notes", &["Ctrl+V"]),
    command("duplicate", "Duplicate what is selected", &["Ctrl+D"]),
    command("delete", "Delete what is selected", &["Delete", "Backspace"]),
    command("quantise", "Quantise the selected notes", &["Ctrl+Q"]),
    command("mute", "Mute the selected notes, or let them play again", &["Alt+M"]),
    command("note_up", "Move the selected notes up", &["Up"]),
    command("note_down", "Move the selected notes down", &["Down"]),
    command("octave_up", "Move the selected notes an octave up", &["Shift+Up"]),
    command("octave_down", "Move the selected notes an octave down", &["Shift+Down"]),
    command("typing_up", "Typing keyboard an octave higher", &["PageUp"]),
    command("typing_down", "Typing keyboard an octave lower", &["PageDown"]),
];

const HELD: &[&str] = &["undo", "redo", "note_up", "note_down", "typing_up", "typing_down", "last_pattern", "next_pattern", "pattern_up", "pattern_down"];

pub const HINTS: &[(&str, &str)] = &[
    ("Z S X D C ... and Q 2 W 3 E ...", "Play notes on the selected channel"),
    ("Number pad 1 to 9", "Choose pattern 1 to 9"),
    ("Click a clip", "Choose it for the pencil. A pattern is also shown in the rack"),
    ("Right click", "Erase notes, steps and clips. Opens a menu on everything else"),
    ("Right click with the select tool", "Open the menu of a clip"),
    ("Right click on the ruler", "Markers, loop and time signature"),
    ("Double click", "Open a clip, add an automation point, or reset a knob"),
    ("Alt while dragging", "Do not snap to the grid"),
    ("Shift while dragging", "Fine control"),
    ("Ctrl+wheel", "Zoom in notes and song"),
    ("Shift+wheel", "Scroll sideways in notes, song and rack"),
    ("Alt+wheel", "Height of the song tracks"),
];

pub fn chord(code: Code, modifiers: Modifiers) -> Option<String> {
    let name = format!("{code:?}");
    let plain = ["ControlLeft", "ControlRight", "ShiftLeft", "ShiftRight", "AltLeft", "AltRight", "SuperLeft", "SuperRight", "CapsLock"];
    if plain.contains(&name.as_str()) || modifiers.logo() {
        return None;
    }
    let short = name.strip_prefix("Key").or(name.strip_prefix("Digit")).or(name.strip_prefix("Arrow")).unwrap_or(&name);
    let held = [(modifiers.control(), "Ctrl+"), (modifiers.alt(), "Alt+"), (modifiers.shift(), "Shift+")];
    let held: String = held.iter().filter(|m| m.0).map(|m| m.1).collect();
    Some(held + short)
}

impl App {
    pub fn key(&mut self, event: keyboard::Event) -> Task<Message> {
        match event {
            keyboard::Event::KeyPressed { key, physical_key, modifiers, repeat, .. } => {
                self.pressed(key, physical_key, modifiers, repeat)
            }
            keyboard::Event::KeyReleased { physical_key: Physical::Code(code), .. } => {
                if let Some((channel, key)) = self.held.remove(&code) {
                    self.controller.note_off(channel, key);
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }

    pub fn keys_of(&self, command: &Command) -> Vec<String> {
        match self.settings.keys.get(command.id) {
            Some(own) => vec![own.clone()],
            None => {
                let taken = |keys: &&&str| !self.settings.keys.values().any(|own| own == **keys);
                command.keys.iter().filter(taken).map(|k| k.to_string()).collect()
            }
        }
    }

    pub fn set_keys(&mut self, id: &str, chord: String) {
        self.settings.keys.retain(|_, own| *own != chord);
        self.settings.keys.insert(id.into(), chord);
        self.settings_changed();
    }

    fn pressed(&mut self, key: Key, physical: Physical, modifiers: Modifiers, repeat: bool) -> Task<Message> {
        if key == Key::Named(Named::Escape) {
            if self.choosing_keys.take().is_some() {
                return Task::none();
            }
            if self.learning.take().is_some() {
                self.toasts.clear();
            } else if self.popup.take().is_none() {
                self.close_dialog();
            }
            return Task::none();
        }
        let Physical::Code(code) = physical else { return Task::none() };
        let Some(chord) = chord(code, modifiers) else { return Task::none() };
        if let Some(id) = self.choosing_keys.take() {
            self.set_keys(id, chord);
            return Task::none();
        }
        if matches!(self.dialog, Some(Dialog::Sound)) {
            return self.editor_key(&chord);
        }
        if let Some(Dialog::Rename { what, .. }) = &self.dialog {
            let what = what.clone();
            let is_again = COMMANDS.iter().any(|c| c.id == "rename_pattern" && self.keys_of(c).contains(&chord));
            if is_again && !repeat {
                self.another_colour(what);
            }
            return Task::none();
        }
        if self.dialog.is_some() {
            return Task::none();
        }
        if let Some(id) = COMMANDS.iter().find(|c| self.keys_of(c).contains(&chord)).map(|c| c.id) {
            if repeat && !HELD.contains(&id) {
                return Task::none();
            }
            return self.run(id).map_or_else(Task::none, |message| self.update(message));
        }
        if let Some(number) = chord.strip_prefix("Numpad").and_then(|n| n.parse().ok()).filter(|n| (1..=9).contains(n)) {
            return self.update(Message::NumberedPattern(number));
        }
        if repeat || modifiers.control() || modifiers.alt() || !self.settings.type_notes {
            return Task::none();
        }
        if let (Some(channel), Some(key)) = (self.channel, piano_key(code, self.octave)) {
            self.held.insert(code, (channel, key));
            self.controller.note_on(channel, key, 0.8);
        }
        Task::none()
    }

    pub(crate) fn run(&mut self, id: &str) -> Option<Message> {
        let notes = self.focus == Focus::Notes && self.shows(Dock::Notes);
        let pick = |a: NotesAct, b: SongAct| Some(if notes { Message::Notes(a) } else { Message::Song(b) });
        let on_notes = |act: NotesAct| notes.then_some(Message::Notes(act));
        if id == "delete" && self.focus == Focus::Patch && self.shows(Dock::Device) {
            return Some(Message::Patch(PatchAct::Remove));
        }
        match id {
            "play" => Some(Message::Play),
            "start" => (!self.is_playing()).then_some(Message::Play),
            "stop" => self.is_playing().then_some(Message::Play),
            "record" => Some(Message::Record),
            "metronome" => Some(Message::Metronome),
            "tap" => Some(Message::Tap),
            "played" => Some(Message::WritePlayed),
            "marker" => Some(Message::Song(SongAct::AddMarker)),
            "mode" => Some(Message::SongMode(!self.song_mode)),
            "rack" => Some(Message::Dock(Dock::Rack)),
            "notes" => Some(Message::Dock(Dock::Notes)),
            "mixer" => Some(Message::Dock(Dock::Mixer)),
            "device" => Some(Message::Dock(Dock::Device)),
            "browser" => Some(Message::ToggleBrowser),
            "motion" => Some(Message::Dock(Dock::Motion)),
            "analysis" => Some(Message::Dock(Dock::Analysis)),
            "last_pattern" => Some(Message::NextPattern(-1)),
            "next_pattern" => Some(Message::NextPattern(1)),
            "rename_pattern" => Some(Message::Rename(Naming::Pattern(self.pattern))),
            "new_pattern" => Some(Message::NamePattern),
            "empty_pattern" => Some(Message::AddPattern),
            "first_empty" => Some(Message::FirstPattern),
            "insert_pattern" => Some(Message::InsertPattern(self.pattern)),
            "copy_pattern" => Some(Message::ClonePattern(self.pattern)),
            "remove_pattern" => Some(Message::RemovePattern(self.pattern)),
            "pattern_up" => Some(Message::MovePattern(self.pattern, -1)),
            "pattern_down" => Some(Message::MovePattern(self.pattern, 1)),
            "show_pattern" => Some(Message::ShowPattern),
            "unique" => Some(Message::Song(SongAct::MakeSelectedUnique)),
            "undo" => Some(Message::Undo),
            "redo" => Some(Message::Redo),
            "new" => Some(Message::New),
            "open" => Some(Message::Open),
            "save" => Some(Message::Save),
            "save_as" => Some(Message::SaveAs),
            "export" => Some(Message::ShowExport),
            "settings" => Some(Message::ShowSettings),
            "keys" => Some(Message::ShowKeys),
            "select_all" => pick(NotesAct::SelectAll, SongAct::SelectAll),
            "duplicate" => pick(NotesAct::Duplicate, SongAct::Duplicate),
            "delete" => pick(NotesAct::Delete, SongAct::Delete),
            "cut" => on_notes(NotesAct::Cut),
            "copy" => on_notes(NotesAct::Copy),
            "paste" => on_notes(NotesAct::Paste),
            "quantise" => on_notes(NotesAct::Quantise),
            "mute" => on_notes(NotesAct::Apply(NoteTool::Mute)),
            "note_up" => on_notes(NotesAct::Transpose(1)),
            "note_down" => on_notes(NotesAct::Transpose(-1)),
            "octave_up" => on_notes(NotesAct::Transpose(12)),
            "octave_down" => on_notes(NotesAct::Transpose(-12)),
            "typing_up" => {
                self.octave = (self.octave + 1).min(4);
                None
            }
            "typing_down" => {
                self.octave = (self.octave - 1).max(-4);
                None
            }
            _ => None,
        }
    }

    pub fn open_popup(&mut self, popup: Popup, at: iced::Point) {
        self.plugin_search.clear();
        match popup {
            Popup::TrackSource(_) | Popup::InsertEnd(_, false) => self.sources = self.device.sources(),
            Popup::InsertEnd(_, true) => self.sources = self.device.sinks(),
            Popup::ZestBay => self.ask_sessions(),
            _ => {}
        }
        self.popup = Some((popup, at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_its_own_keys() {
        let mut seen = std::collections::HashSet::new();
        for command in COMMANDS {
            assert!(command.keys.iter().all(|k| seen.insert(*k)), "{}", command.name);
        }
        assert_eq!(chord(Code::KeyS, Modifiers::CTRL | Modifiers::SHIFT).as_deref(), Some("Ctrl+Shift+S"));
        assert_eq!(chord(Code::ArrowUp, Modifiers::empty()).as_deref(), Some("Up"));
        assert_eq!(chord(Code::ShiftLeft, Modifiers::SHIFT), None);
    }

    #[test]
    fn typing_keys_are_a_piano() {
        assert_eq!(piano_key(Code::KeyZ, 0), Some(48));
        assert_eq!(piano_key(Code::KeyQ, 0), Some(60));
        assert_eq!(piano_key(Code::Digit2, 1), Some(73));
        assert_eq!(piano_key(Code::KeyP, 4), Some(124));
        assert_eq!(piano_key(Code::KeyA, 0), None);
    }
}
