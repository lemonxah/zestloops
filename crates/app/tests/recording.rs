use std::path::PathBuf;
use std::time::Duration;

use iced::Size;
use iced_test::Simulator;
use zeststepper::app::{App, Options};
use zeststepper::message::{Dock, Message, SettingsAct, SongAct};
use zeststepper::record::{AtEnd, Begins};
use zeststepper_engine::live::Taken;
use zeststepper_model::{ChannelId, ClipSource, Note};

fn app(begins: Begins, at_end: AtEnd) -> (App, ChannelId) {
    let mut app = App::boot(Options { silent: true, isolated: true, open: None }).0;
    let _ = app.update(Message::Resized(iced::window::Id::unique(), Size::new(1500.0, 920.0)));
    let _ = app.update(Message::Settings(SettingsAct::Begins(begins)));
    let _ = app.update(Message::Settings(SettingsAct::AtEnd(at_end)));
    let channel = app.project().channels[4].id;
    let _ = app.update(Message::Channel(channel));
    app.edit("Tempo", |p| p.bpm = 240.0);
    let _ = app.update(Message::Record);
    (app, channel)
}

fn wait(app: &mut App, milliseconds: u64) {
    for _ in 0..milliseconds / 10 {
        std::thread::sleep(Duration::from_millis(10));
        let _ = app.update(Message::Tick);
    }
}

fn notes(app: &App, channel: ChannelId) -> Vec<Note> {
    app.current_pattern().notes_of(channel).to_vec()
}

fn said(app: &App, words: &str) -> bool {
    app.toasts.iter().any(|t| t.text.contains(words))
}

#[test]
fn the_first_note_starts_the_recording() {
    let (mut app, channel) = app(Begins::FirstNote, AtEnd::Turns);
    let _ = app.update(Message::Play);
    wait(&mut app, 200);
    assert!(app.is_playing() && app.is_waiting());
    assert_eq!(app.tick(), 0.0);
    app.controller.note_on(channel, 64, 0.7);
    wait(&mut app, 100);
    assert!(!app.is_waiting() && app.tick() > 0.0);
    let held = app.held_notes(channel);
    assert_eq!((held.len(), held[0].key, held[0].start), (1, 64, 0));
    app.controller.note_off(channel, 64);
    wait(&mut app, 50);
    let _ = app.update(Message::Play);
    let notes = notes(&app, channel);
    assert_eq!(notes.iter().map(|n| (n.start, n.key)).collect::<Vec<_>>(), [(0, 64)]);
    assert!(app.held_notes(channel).is_empty() && said(&app, "Recorded 1 note into"));
    let _ = app.update(Message::Play);
    wait(&mut app, 50);
    let _ = app.update(Message::Record);
    assert!(!app.is_playing() && !app.is_waiting());
}

#[test]
fn an_empty_pattern_grows_with_the_performance() {
    let (mut app, channel) = app(Begins::Now, AtEnd::ByContent);
    let _ = app.update(Message::Play);
    wait(&mut app, 100);
    app.controller.note_on(channel, 60, 0.7);
    wait(&mut app, 1300);
    app.controller.note_off(channel, 60);
    wait(&mut app, 50);
    app.controller.note_on(channel, 62, 0.7);
    wait(&mut app, 50);
    let _ = app.update(Message::Play);
    let notes = notes(&app, channel);
    assert_eq!(notes.iter().map(|n| n.key).collect::<Vec<_>>(), [60, 62]);
    assert!(notes[0].length > 4000 && notes[1].start > notes[0].start + 4000, "{notes:?}");
    let steps = app.current_pattern().steps;
    assert_eq!(steps, app.current_pattern().last_step().div_ceil(16) * 16);
    let _ = app.update(Message::Undo);
    assert_eq!((app.current_pattern().steps, app.current_pattern().last_step()), (16, 0));
}

#[test]
fn a_pattern_that_goes_round_keeps_its_length() {
    let (mut app, channel) = app(Begins::Now, AtEnd::Turns);
    let _ = app.update(Message::Play);
    wait(&mut app, 800);
    app.controller.note_on(channel, 60, 0.7);
    wait(&mut app, 400);
    app.controller.note_off(channel, 60);
    wait(&mut app, 100);
    let _ = app.update(Message::Play);
    let notes = notes(&app, channel);
    assert_eq!((notes.len(), app.current_pattern().steps), (1, 16), "{notes:?}");
    assert_eq!(notes[0].start + notes[0].length, 16 * 240);
}

#[test]
fn notes_beside_the_clips_of_a_song_make_a_new_clip() {
    let (mut app, channel) = app(Begins::Now, AtEnd::Turns);
    let lane = app.project().lanes[0].id;
    let _ = app.update(Message::Song(SongAct::Add { lane, start: 0 }));
    let _ = app.update(Message::SongMode(true));
    let first = app.pattern;
    let _ = app.update(Message::Play);
    wait(&mut app, 50);
    let taken = |key: u8, on: bool, tick: f64| Taken { channel: 0, recording: true, key, velocity: 0.7, on, tick, seconds: tick / 3840.0, running: true };
    app.record_live(vec![(channel, taken(60, true, 960.0)), (channel, taken(60, false, 1440.0))]);
    assert_eq!((app.pattern, notes(&app, channel).len()), (first, 1));
    app.record_live(vec![(channel, taken(64, true, 3840.0 * 2.0 + 480.0)), (channel, taken(64, false, 3840.0 * 3.0 + 480.0))]);
    let new = app.pattern;
    assert_ne!(new, first);
    let clip = *app.project().clips.iter().find(|c| c.source == ClipSource::Pattern(new)).unwrap();
    assert_eq!(clip.start, 3840 * 2);
    let written = notes(&app, channel);
    assert_eq!((written.len(), written[0].start, written[0].length), (1, 480, 3840));
    app.record_live(vec![(channel, taken(65, true, 3840.0 * 2.0 + 960.0)), (channel, taken(65, false, 3840.0 * 2.0 + 1200.0))]);
    assert_eq!((app.pattern, notes(&app, channel).len()), (new, 2));
    let _ = app.update(Message::Play);
    assert_eq!(app.project().clips.len(), 2);
}

#[test]
fn a_song_clip_grows_while_it_is_recorded() {
    let (mut app, channel) = app(Begins::Now, AtEnd::Turns);
    let _ = app.update(Message::SongMode(true));
    let _ = app.update(Message::Play);
    wait(&mut app, 100);
    app.controller.note_on(channel, 60, 0.7);
    wait(&mut app, 2300);
    app.controller.note_off(channel, 60);
    wait(&mut app, 50);
    let _ = app.update(Message::Play);
    let project = app.project();
    assert_eq!(project.clips.len(), 1);
    let (clip, pattern) = (&project.clips[0], app.current_pattern());
    assert_eq!((clip.start, clip.length, clip.source), (0, pattern.length(), ClipSource::Pattern(pattern.id)));
    let notes = notes(&app, channel);
    assert!(notes.len() == 1 && notes[0].length > 2 * 3840, "{notes:?}");
    assert_eq!(pattern.steps, 48);
}

#[test]
fn notes_stay_as_they_were_played_without_the_grid() {
    for lines_up in [true, false] {
        let (mut app, channel) = app(Begins::Now, AtEnd::Turns);
        let _ = app.update(Message::Settings(SettingsAct::LinesUp(lines_up)));
        let _ = app.update(Message::Play);
        wait(&mut app, 30);
        let taken = |on: bool, tick: f64| Taken { channel: 0, recording: true, key: 60, velocity: 0.7, on, tick, seconds: tick / 3840.0, running: true };
        app.record_live(vec![(channel, taken(true, 1050.0)), (channel, taken(false, 1383.0))]);
        let note = notes(&app, channel)[0];
        assert_eq!(note.start.is_multiple_of(240), lines_up, "{note:?}");
        assert_eq!(note.length, if lines_up { 240 } else { 333 });
    }
}

#[test]
fn a_recording_without_notes_says_so() {
    let (mut app, _) = app(Begins::Now, AtEnd::ByContent);
    let _ = app.update(Message::Play);
    wait(&mut app, 1300);
    let _ = app.update(Message::Play);
    assert!(said(&app, "Nothing was recorded. No MIDI keyboard is connected"));
    assert_eq!(app.current_pattern().steps, 16);
}

fn shoot(app: &App, name: &str) {
    let Some(folder) = std::env::var_os("ZESTSTEPPER_SCREENS").map(PathBuf::from) else { return };
    let mut ui = Simulator::with_size(iced::Settings::default(), app.size, app.view());
    let backend = std::env::var("ICED_TEST_BACKEND").unwrap_or_else(|_| "wgpu".into());
    let _ = std::fs::remove_file(folder.join(format!("{name}-{backend}.png")));
    ui.snapshot(&zeststepper::theme::iced_theme()).unwrap().matches_image(folder.join(name)).unwrap();
}

#[test]
fn the_choices_of_a_recording_are_shown_while_it_is_armed() {
    let (mut app, channel) = app(Begins::FirstNote, AtEnd::ByContent);
    app.keyboards = vec!["Stage Piano".into()];
    let _ = app.update(Message::OpenNotes(channel));
    app.keyboards = vec!["Stage Piano".into()];
    shoot(&app, "80-armed");
    let _ = app.update(Message::Play);
    wait(&mut app, 60);
    app.controller.note_on(channel, 72, 0.8);
    app.controller.note_on(channel, 76, 0.8);
    wait(&mut app, 300);
    assert!(app.notes.top > 76.0 && app.notes.top < 84.0, "{}", app.notes.top);
    app.keyboards = vec!["Stage Piano".into()];
    app.controller.shared.midi.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    app.watch_keyboards();
    shoot(&app, "81-recording");
    app.controller.note_off(channel, 72);
    app.controller.note_off(channel, 76);
    app.controller.note_on(channel, 48, 0.8);
    wait(&mut app, 2600);
    assert!(app.notes.top > 48.0 && app.notes.top < 62.0 && app.notes.from > 0.0, "{} {}", app.notes.top, app.notes.from);
    shoot(&app, "83-recording-on");
    let _ = app.update(Message::Play);
    assert_eq!(app.notes.from, 0.0);
    let _ = app.update(Message::Resized(iced::window::Id::unique(), Size::new(900.0, 700.0)));
    let _ = app.update(Message::Dock(Dock::Rack));
    app.keyboards = vec!["Stage Piano".into()];
    shoot(&app, "82-armed-narrow");
}

#[test]
fn pressed_keys_light_up_beside_the_notes() {
    let (mut app, channel) = app(Begins::Now, AtEnd::Turns);
    let _ = app.update(Message::Record);
    let _ = app.update(Message::OpenNotes(channel));
    let lit = |app: &App| {
        let roll = app.roll(app.project().channel(channel).unwrap());
        (0..128u8).filter(|key| roll.pressed >> key & 1 == 1).collect::<Vec<_>>()
    };
    for key in [84, 87, 91] {
        app.controller.note_on(channel, key, 0.8);
    }
    wait(&mut app, 60);
    assert_eq!(lit(&app), [84, 87, 91]);
    assert!(app.notes.top >= 91.0 && app.notes.top < 94.0, "{}", app.notes.top);
    shoot(&app, "84-pressed-keys");
    app.controller.note_off(channel, 87);
    wait(&mut app, 60);
    assert_eq!(lit(&app), [84, 91]);
    let _ = app.update(Message::Channel(app.project().channels[0].id));
    wait(&mut app, 60);
    assert!(lit(&app).is_empty());
}

#[test]
fn a_recording_survives_changes_to_the_project() {
    let (mut app, channel) = app(Begins::Now, AtEnd::Grows);
    let first = app.pattern;
    let _ = app.update(Message::Play);
    wait(&mut app, 50);
    app.controller.note_on(channel, 60, 0.7);
    wait(&mut app, 200);
    app.controller.note_off(channel, 60);
    wait(&mut app, 50);
    assert_eq!(notes(&app, channel).len(), 1);
    let _ = app.update(Message::Undo);
    assert!(notes(&app, channel).is_empty());
    app.controller.note_on(channel, 62, 0.7);
    wait(&mut app, 100);
    let second = app.edit("Add pattern", |p| p.add_pattern());
    let _ = app.update(Message::Pattern(second));
    wait(&mut app, 100);
    app.controller.note_off(channel, 62);
    wait(&mut app, 50);
    let keys = |app: &App, id| app.project().pattern(id).unwrap().notes_of(channel).iter().map(|n| n.key).collect::<Vec<_>>();
    assert_eq!((keys(&app, first), keys(&app, second)), (vec![62], vec![]));
    app.controller.note_on(channel, 64, 0.7);
    wait(&mut app, 100);
    app.edit("Remove channel", |p| p.remove_channel(channel));
    wait(&mut app, 100);
    let _ = app.update(Message::Play);
    assert!(app.project().patterns.iter().all(|p| !p.notes.contains_key(&channel)));
    assert!(!app.is_playing() && app.controller.shared.pressed_keys() == 0);
}

#[test]
fn a_loop_in_the_song_is_recorded_into_one_clip() {
    let (mut app, channel) = app(Begins::Now, AtEnd::Turns);
    let _ = app.update(Message::SongMode(true));
    let _ = app.update(Message::Song(SongAct::Loop(Some((3840, 7680)))));
    let _ = app.update(Message::Play);
    wait(&mut app, 30);
    let taken = |key: u8, on: bool, tick: f64, seconds: f64| Taken { channel: 0, recording: true, key, velocity: 0.7, on, tick, seconds, running: true };
    app.record_live(vec![(channel, taken(60, true, 5760.0, 1.0)), (channel, taken(60, false, 6720.0, 1.25))]);
    app.record_live(vec![(channel, taken(62, true, 7440.0, 1.5)), (channel, taken(62, false, 4080.0, 1.625))]);
    app.record_live(vec![(channel, taken(64, true, 4320.0, 2.0)), (channel, taken(64, false, 4800.0, 2.125))]);
    app.record_live(vec![(channel, taken(65, true, 7670.0, 3.0)), (channel, taken(65, false, 4080.0, 3.0651))]);
    wait(&mut app, 1200);
    let _ = app.update(Message::Play);
    let project = app.project();
    assert_eq!(project.clips.iter().map(|c| (c.start, c.length)).collect::<Vec<_>>(), [(3840, 3840)]);
    let written: Vec<_> = notes(&app, channel).iter().map(|n| (n.key, n.start, n.length)).collect();
    assert_eq!(written, [(65, 0, 240), (64, 480, 480), (60, 1920, 960), (62, 3600, 240)]);
}
