use iced::keyboard::key::{Code, Physical};
use iced::keyboard::{self, Key, Location, Modifiers};
use zeststepper::app::{App, Options};
use zeststepper::dialogs::Dialog;
use zeststepper::message::{DeviceChoice, Dock, Message, SongAct};
use zeststepper_model::{ClipSource, Note};

const BOTH: Modifiers = Modifiers::CTRL.union(Modifiers::SHIFT);

fn app() -> App {
    App::boot(Options { silent: true, isolated: true, open: None }).0
}

fn press(app: &mut App, code: Code, modifiers: Modifiers) {
    let key = if code == Code::Escape { Key::Named(keyboard::key::Named::Escape) } else { Key::Unidentified };
    let _ = app.update(Message::Key(keyboard::Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    }));
}

fn names(app: &App) -> Vec<String> {
    app.project().patterns.iter().map(|p| p.name.clone()).collect()
}

fn kick(app: &mut App) {
    let channel = app.project().channels[0].id;
    let _ = app.update(Message::Step(channel, 0, true));
    let _ = app.update(Message::StepsDone);
}

#[test]
fn a_new_pattern_is_named_at_once() {
    let mut app = app();
    kick(&mut app);
    press(&mut app, Code::F4, Modifiers::empty());
    assert!(matches!(&app.dialog, Some(Dialog::Rename { text, .. }) if text == "Pattern 2"));
    let color = app.current_pattern().color;
    press(&mut app, Code::F2, Modifiers::empty());
    assert_ne!(app.current_pattern().color, color);
    let _ = app.update(Message::Text("Verse".into()));
    let _ = app.update(Message::Submit);
    assert_eq!((names(&app), app.dialog.is_none()), (vec!["Pattern 1".into(), "Verse".into()], true));
    assert_eq!(app.current_pattern().name, "Verse");
    press(&mut app, Code::F4, Modifiers::empty());
    press(&mut app, Code::Escape, Modifiers::empty());
    assert_eq!((names(&app).len(), app.current_pattern().name.as_str()), (3, "Pattern 3"));
}

#[test]
fn an_empty_pattern_is_used_before_a_new_one_is_made() {
    let mut app = app();
    kick(&mut app);
    let first = app.pattern;
    press(&mut app, Code::F4, Modifiers::CTRL);
    let second = app.pattern;
    assert!(app.dialog.is_none() && second != first);
    press(&mut app, Code::Numpad1, Modifiers::empty());
    assert_eq!(app.pattern, first);
    press(&mut app, Code::F4, Modifiers::CTRL);
    assert_eq!((app.pattern, names(&app).len()), (second, 2));
    press(&mut app, Code::F4, Modifiers::CTRL);
    assert_eq!(names(&app).len(), 3);
    press(&mut app, Code::F4, Modifiers::SHIFT);
    assert_eq!(app.pattern, second);
    press(&mut app, Code::NumpadAdd, Modifiers::empty());
    press(&mut app, Code::NumpadAdd, Modifiers::empty());
    assert_eq!(app.pattern, first);
    press(&mut app, Code::NumpadSubtract, Modifiers::empty());
    assert_eq!(app.current_pattern().name, "Pattern 3");
    press(&mut app, Code::Numpad9, Modifiers::empty());
    assert_eq!(app.current_pattern().name, "Pattern 3");
}

#[test]
fn the_list_of_patterns_is_changed_with_keys() {
    let mut app = app();
    kick(&mut app);
    press(&mut app, Code::Insert, BOTH);
    assert_eq!(names(&app), ["Pattern 2", "Pattern 1"]);
    press(&mut app, Code::ArrowDown, BOTH);
    assert_eq!((names(&app), app.current_pattern().name.as_str()), (vec!["Pattern 1".into(), "Pattern 2".into()], "Pattern 2"));
    press(&mut app, Code::Numpad1, Modifiers::empty());
    press(&mut app, Code::KeyC, BOTH);
    assert_eq!(names(&app), ["Pattern 1", "Pattern 1 copy", "Pattern 2"]);
    press(&mut app, Code::Delete, BOTH);
    assert_eq!(names(&app), ["Pattern 1", "Pattern 2"]);
    press(&mut app, Code::KeyP, BOTH);
    assert!(app.browser_open && app.browser.tab == zeststepper::browser::Tab::Project);
}

#[test]
fn a_double_click_opens_written_notes_or_the_steps() {
    let mut app = app();
    let (lane, first, synth) = (app.project().lanes[0].id, app.pattern, app.project().channels[4].id);
    kick(&mut app);
    let _ = app.update(Message::AddPattern);
    let second = app.pattern;
    app.edit("Notes", |p| p.set_notes(second, synth, vec![Note::new(0, 960, 64)]));
    let ids = [(first, 0), (second, 3840)].map(|(id, at)| app.edit("Place", |p| p.add_clip(lane, at, 3840, ClipSource::Pattern(id))));
    let _ = app.update(Message::Dock(Dock::Mixer));
    let _ = app.update(Message::Song(SongAct::Open(ids[0])));
    assert_eq!((app.dock, app.pattern), (Dock::Rack, first));
    let _ = app.update(Message::Song(SongAct::Open(ids[1])));
    assert_eq!((app.dock, app.pattern, app.channel), (Dock::Notes, second, Some(synth)));
}

#[test]
fn selected_clips_get_their_own_pattern() {
    let mut app = app();
    kick(&mut app);
    let (lane, pattern) = (app.project().lanes[0].id, app.pattern);
    let place = |app: &mut App, at| app.edit("Place", |p| p.add_clip(lane, at, 3840, ClipSource::Pattern(pattern)));
    let ids: Vec<_> = (0..3).map(|i| place(&mut app, i * 3840)).collect();
    let _ = app.update(Message::Song(SongAct::Pick(ids[1], ids[1..].to_vec())));
    press(&mut app, Code::KeyV, BOTH);
    let sources: Vec<_> = app.project().clips.iter().map(|c| c.source).collect();
    assert_eq!(app.project().patterns.len(), 2);
    assert!(sources[0] == ClipSource::Pattern(pattern) && sources[1] == sources[2] && sources[1] != sources[0]);
    assert_eq!(sources[1], ClipSource::Pattern(app.pattern));
}

#[test]
fn a_pattern_is_transposed_by_a_typed_number() {
    let mut app = app();
    let (pattern, synth) = (app.pattern, app.project().channels[4].id);
    app.edit("Notes", |p| p.set_notes(pattern, synth, vec![Note::new(0, 960, 64)]));
    for (text, key) in [("-5", 59), ("+12", 71), ("much", 71)] {
        let _ = app.update(Message::Rename(zeststepper::message::Naming::Transpose(pattern)));
        let _ = app.update(Message::Text(text.into()));
        let _ = app.update(Message::Submit);
        assert_eq!(app.current_pattern().notes_of(synth)[0].key, key);
    }
}

#[test]
fn a_pattern_rendered_alone_keeps_its_own_effects_only() {
    let mut app = app();
    kick(&mut app);
    let (pattern, master) = (app.pattern, app.project().master().id);
    let _ = app.update(Message::Effect(master, DeviceChoice::BuiltIn("limiter")));
    let _ = app.update(Message::PatternEffect(pattern, DeviceChoice::BuiltIn("flanger")));
    let lane = app.project().lanes[0].id;
    let _ = app.update(Message::Song(SongAct::Add { lane, start: 0 }));
    let alone = zeststepper::bounce::alone(app.project(), app.project().clips[0].id).unwrap();
    let left: Vec<_> = alone.master().slots.iter().map(|s| zeststepper::params::device_name(&s.device)).collect();
    assert_eq!(left, ["Flanger"]);
}
