use iced::keyboard::{self, Modifiers};
use iced::widget::canvas::Program;
use iced::{Event, Point, Rectangle, Size, mouse};
use zestloops::app::{App, Options};
use zestloops::automate::{Form, Goal};
use zestloops::message::{Dock, Message, MotionAct, NotesAct, Popup, Snap, SongAct, Tool};
use zestloops::notes::{KEYS_WIDTH, RULER, RollState, VELOCITY};
use zestloops::song::{HEAD, LanesState};
use zestloops_model::{ClipSource, Curve, Note};

const ORIGIN: Point = Point::new(100.0, 50.0);

struct Hand {
    app: App,
    size: Size,
    at: Point,
    roll: RollState,
    lanes: LanesState,
    on_song: bool,
}

impl Hand {
    fn new(on_song: bool) -> Self {
        let mut app = App::boot(Options { silent: true, isolated: true, open: None }).0;
        let channel = app.project().channels[4].id;
        let _ = app.update(Message::Channel(channel));
        let _ = app.update(Message::Dock(Dock::Notes));
        let _ = app.update(Message::Song(SongAct::Snap(Snap::Beat)));
        app.notes.top = 70.0;
        Self { app, size: Size::new(1200.0, 420.0), at: Point::ORIGIN, roll: RollState::default(), lanes: LanesState::default(), on_song }
    }

    fn send(&mut self, event: Event) {
        let bounds = Rectangle::new(ORIGIN, self.size);
        let cursor = mouse::Cursor::Available(self.at + iced::Vector::new(ORIGIN.x, ORIGIN.y));
        let action = if self.on_song {
            self.app.lanes().update(&mut self.lanes, &event, bounds, cursor)
        } else {
            let roll = self.app.roll(self.app.current_channel().unwrap());
            roll.update(&mut self.roll, &event, bounds, cursor)
        };
        if let Some(message) = action.and_then(|a| a.into_inner().0) {
            let _ = self.app.update(message);
        }
    }

    fn cursor(&self) -> mouse::Interaction {
        let bounds = Rectangle::new(ORIGIN, self.size);
        let cursor = mouse::Cursor::Available(self.at + iced::Vector::new(ORIGIN.x, ORIGIN.y));
        if self.on_song {
            self.app.lanes().mouse_interaction(&self.lanes, bounds, cursor)
        } else {
            self.app.roll(self.app.current_channel().unwrap()).mouse_interaction(&self.roll, bounds, cursor)
        }
    }

    fn move_to(&mut self, at: Point) {
        self.at = at;
        let position = at + iced::Vector::new(ORIGIN.x, ORIGIN.y);
        self.send(Event::Mouse(mouse::Event::CursorMoved { position }));
    }

    fn press(&mut self, button: mouse::Button, at: Point) {
        self.move_to(at);
        self.send(Event::Mouse(mouse::Event::ButtonPressed(button)));
    }

    fn release(&mut self, button: mouse::Button) {
        self.send(Event::Mouse(mouse::Event::ButtonReleased(button)));
    }

    fn click(&mut self, at: Point) {
        self.press(mouse::Button::Left, at);
        self.release(mouse::Button::Left);
    }

    fn right_click(&mut self, at: Point) {
        self.press(mouse::Button::Right, at);
        self.release(mouse::Button::Right);
    }

    fn drag(&mut self, from: Point, to: Point) {
        self.press(mouse::Button::Left, from);
        for i in 1..=8 {
            let part = i as f32 / 8.0;
            self.move_to(Point::new(from.x + (to.x - from.x) * part, from.y + (to.y - from.y) * part));
        }
        self.release(mouse::Button::Left);
    }

    fn hold(&mut self, modifiers: Modifiers) {
        self.send(Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)));
    }

    fn notes(&self) -> Vec<Note> {
        self.app.current_notes().into_iter().map(|n| n.0).collect()
    }

    fn note_at(&self, tick: f64, key: u8) -> Point {
        let v = &self.app.notes;
        let x = KEYS_WIDTH + ((tick - v.from) * v.scale as f64) as f32;
        Point::new(x, RULER + (v.top - key as f32 + 0.5) * v.key_height)
    }

    fn song_at(&self, tick: f64, row: usize, part: f32) -> Point {
        let v = &self.app.song;
        let x = HEAD + ((tick - v.from) * v.scale as f64) as f32;
        Point::new(x, RULER + (row as f32 + part - v.top) * v.lane_height)
    }

    fn undo_count(&mut self) -> usize {
        let mut count = 0;
        while self.app.history.undo_label().is_some() {
            let _ = self.app.update(Message::Undo);
            count += 1;
        }
        count
    }
}

#[test]
fn notes_are_drawn_moved_resized_and_erased() {
    let mut hand = Hand::new(false);
    hand.click(hand.note_at(500.0, 64));
    assert_eq!(hand.notes(), [Note::new(480, 240, 64)]);
    hand.drag(hand.note_at(560.0, 64), hand.note_at(1050.0, 67));
    assert_eq!((hand.notes()[0].start, hand.notes()[0].key), (960, 67));
    hand.drag(hand.note_at(1198.0, 67), hand.note_at(1690.0, 67));
    assert_eq!((hand.notes()[0].start, hand.notes()[0].length), (960, 720));
    hand.click(hand.note_at(10.0, 60));
    assert_eq!(hand.notes()[0], Note::new(0, 720, 60), "a new note gets the last length");
    hand.right_click(hand.note_at(100.0, 60));
    assert_eq!(hand.notes().len(), 1);
    assert_eq!(hand.undo_count(), 5);
    assert!(hand.notes().is_empty());
}

#[test]
fn a_chord_a_cut_and_a_band() {
    let mut hand = Hand::new(false);
    let _ = hand.app.update(Message::Notes(NotesAct::Chord(zestloops::message::Chord::Minor)));
    let _ = hand.app.update(Message::Notes(NotesAct::Length(960)));
    hand.click(hand.note_at(0.0, 60));
    assert_eq!(hand.notes().iter().map(|n| n.key).collect::<Vec<_>>(), [60, 63, 67]);
    let _ = hand.app.update(Message::Notes(NotesAct::Tool(Tool::Cut)));
    hand.click(hand.note_at(490.0, 63));
    assert_eq!(hand.notes().iter().filter(|n| n.key == 63).map(|n| (n.start, n.length)).collect::<Vec<_>>(), [(0, 480), (480, 480)]);
    let _ = hand.app.update(Message::Notes(NotesAct::Tool(Tool::Select)));
    hand.drag(hand.note_at(1500.0, 65), hand.note_at(100.0, 59));
    assert_eq!(hand.app.notes.selected.len(), 3);
    let _ = hand.app.update(Message::Notes(NotesAct::Delete));
    assert_eq!(hand.notes().iter().map(|n| n.key).collect::<Vec<_>>(), [67]);
    hand.click(hand.note_at(100.0, 67));
    let _ = hand.app.update(Message::Notes(NotesAct::Copy));
    let _ = hand.app.update(Message::Notes(NotesAct::Duplicate));
    assert_eq!(hand.notes().iter().map(|n| n.start).collect::<Vec<_>>(), [0, 960]);
}

#[test]
fn alt_switches_the_grid_off_and_the_wheel_moves_the_view() {
    let mut hand = Hand::new(false);
    hand.hold(Modifiers::ALT);
    hand.click(hand.note_at(505.0, 64));
    assert!((hand.notes()[0].start as i32 - 505).abs() < 9, "at {}", hand.notes()[0].start);
    hand.hold(Modifiers::CTRL);
    let scale = hand.app.notes.scale;
    hand.send(Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Lines { x: 0.0, y: 2.0 } }));
    assert!(hand.app.notes.scale > scale);
    hand.hold(Modifiers::SHIFT);
    hand.send(Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Lines { x: 0.0, y: -3.0 } }));
    assert!(hand.app.notes.from > 0.0);
}

#[test]
fn velocities_are_painted_in_the_bottom_lane() {
    let mut hand = Hand::new(false);
    hand.click(hand.note_at(0.0, 64));
    hand.click(hand.note_at(960.0, 64));
    let _ = hand.app.update(Message::Notes(NotesAct::Put(hand.notes().into_iter().map(|n| (n, false)).collect())));
    let bottom = |hand: &Hand, tick: f64, part: f32| Point::new(hand.note_at(tick, 64).x + 1.0, hand.size.height - 6.0 - part * (VELOCITY - 14.0));
    let (from, to) = (bottom(&hand, 0.0, 0.25), bottom(&hand, 0.0, 0.5));
    hand.drag(from, to);
    let velocities: Vec<f32> = hand.notes().iter().map(|n| n.velocity).collect();
    assert!((velocities[0] - 0.5).abs() < 0.03 && velocities[1] == 0.8, "{velocities:?}");
}

#[test]
fn clips_are_painted_moved_resized_cut_and_erased() {
    let mut hand = Hand::new(true);
    hand.drag(hand.song_at(100.0, 0, 0.5), hand.song_at(3840.0 * 3.5, 0, 0.5));
    let starts = |hand: &Hand| {
        let mut all: Vec<_> = hand.app.project().clips.iter().map(|c| (c.start, c.length)).collect();
        all.sort();
        all
    };
    assert_eq!(starts(&hand), [(0, 3840), (3840, 3840), (7680, 3840), (11520, 3840)]);
    hand.drag(hand.song_at(2000.0, 0, 0.5), hand.song_at(2000.0 + 960.0, 2, 0.5));
    let moved = *hand.app.project().clips.iter().find(|c| c.start == 960).unwrap();
    assert_eq!(moved.lane, hand.app.project().lanes[2].id);
    hand.drag(hand.song_at(4790.0, 2, 0.5), hand.song_at(4790.0 + 1920.0, 2, 0.5));
    assert!(starts(&hand).contains(&(960, 5760)));
    hand.drag(hand.song_at(970.0, 2, 0.5), hand.song_at(970.0 + 960.0, 2, 0.5));
    let clip = *hand.app.project().clips.iter().find(|c| c.id == moved.id).unwrap();
    assert_eq!((clip.start, clip.offset, clip.length), (1920, 960, 4800));
    let _ = hand.app.update(Message::Song(SongAct::Tool(Tool::Cut)));
    hand.click(hand.song_at(3850.0, 2, 0.5));
    assert_eq!(hand.app.project().clips.len(), 5);
    let _ = hand.app.update(Message::Song(SongAct::Tool(Tool::Draw)));
    hand.right_click(hand.song_at(3000.0, 2, 0.5));
    assert_eq!(hand.app.project().clips.len(), 4);
    assert_eq!(hand.undo_count(), 6);
    assert!(hand.app.project().clips.is_empty());
}

#[test]
fn a_fast_mouse_leaves_no_gaps() {
    let mut hand = Hand::new(true);
    hand.press(mouse::Button::Left, hand.song_at(100.0, 0, 0.5));
    hand.move_to(hand.song_at(3840.0 * 5.5, 0, 0.5));
    hand.release(mouse::Button::Left);
    assert_eq!(hand.app.project().clips.len(), 6);
    hand.press(mouse::Button::Right, hand.song_at(3840.0 * 0.5, 0, 0.5));
    hand.move_to(hand.song_at(3840.0 * 4.5, 0, 0.5));
    hand.release(mouse::Button::Right);
    assert_eq!(hand.app.project().clips.len(), 1);
    let mut hand = Hand::new(false);
    for start in [0.0, 480.0, 960.0, 1440.0] {
        hand.click(hand.note_at(start + 30.0, 60));
    }
    hand.press(mouse::Button::Right, hand.note_at(10.0, 60));
    hand.move_to(hand.note_at(1000.0, 60));
    hand.release(mouse::Button::Right);
    assert_eq!(hand.notes().iter().map(|n| n.start).collect::<Vec<_>>(), [1440]);
}

#[test]
fn loops_menus_and_muting_in_the_song() {
    let mut hand = Hand::new(true);
    hand.click(hand.song_at(100.0, 1, 0.5));
    hand.press(mouse::Button::Right, Point::new(hand.song_at(3840.0, 0, 0.0).x, 8.0));
    hand.move_to(Point::new(hand.song_at(11520.0, 0, 0.0).x, 8.0));
    hand.release(mouse::Button::Right);
    assert_eq!(hand.app.project().loop_region, Some((3840, 11520)));
    hand.right_click(Point::new(hand.song_at(3840.0, 0, 0.0).x, 8.0));
    assert!(matches!(hand.app.popup, Some((Popup::Ruler(3840), _))), "{:?}", hand.app.popup);
    assert_eq!(hand.app.project().loop_region, Some((3840, 11520)));
    let _ = hand.app.update(Message::Song(SongAct::Loop(None)));
    let _ = hand.app.update(Message::ClosePopup);
    assert_eq!(hand.app.project().loop_region, None);
    let _ = hand.app.update(Message::Song(SongAct::Tool(Tool::Select)));
    hand.right_click(hand.song_at(200.0, 1, 0.5));
    assert!(matches!(hand.app.popup, Some((Popup::Clip(_), _))));
    let _ = hand.app.update(Message::ClosePopup);
    hand.click(Point::new(HEAD - 16.0, hand.song_at(0.0, 1, 0.5).y));
    assert!(hand.app.project().lanes[1].mute);
    hand.click(hand.song_at(200.0, 1, 0.5));
    hand.click(hand.song_at(200.0, 1, 0.5));
    assert_eq!(hand.app.focus, zestloops::app::Focus::Song);
    hand.click(Point::new(hand.song_at(7680.0, 0, 0.0).x, 8.0));
    assert!((hand.app.tick() - 7680.0).abs() < 1.0);
}

#[test]
fn the_song_is_dragged_with_the_hand_and_the_middle_button() {
    let mut hand = Hand::new(true);
    let _ = hand.app.update(Message::Song(SongAct::Scroll { ticks: 9600.0, lanes: 2.0 }));
    let place = |hand: &Hand, at: Point| hand.app.song.from + ((at.x - HEAD) / hand.app.song.scale) as f64;
    let (from, to) = (Point::new(700.0, 200.0), Point::new(500.0, 160.0));
    for (tool, button) in [(Tool::Hand, mouse::Button::Left), (Tool::Draw, mouse::Button::Middle)] {
        let _ = hand.app.update(Message::Song(SongAct::Tool(tool)));
        let (held, top) = (place(&hand, from), hand.app.song.top);
        hand.press(button, from);
        assert_eq!(hand.cursor(), mouse::Interaction::Grabbing);
        hand.move_to(to);
        assert!((place(&hand, to) - held).abs() < 1.0);
        assert!((hand.app.song.top - top - 40.0 / hand.app.song.lane_height).abs() < 0.01);
        hand.move_to(Point::new(9000.0, 5000.0));
        assert_eq!((hand.app.song.from, hand.app.song.top), (0.0, 0.0));
        assert_eq!(hand.cursor(), mouse::Interaction::Grabbing, "outside too");
        hand.move_to(from);
        assert!((place(&hand, from) - held).abs() < 1.0, "the held place stays under the mouse");
        hand.release(button);
        hand.move_to(to);
        assert!((place(&hand, from) - held).abs() < 1.0, "a released view stays");
    }
    assert!(hand.app.project().clips.is_empty() && hand.undo_count() == 0);
    let _ = hand.app.update(Message::Song(SongAct::Tool(Tool::Hand)));
    assert_eq!(hand.cursor(), mouse::Interaction::Grab);
}

#[test]
fn the_notes_are_dragged_with_the_hand_and_the_middle_button() {
    let mut hand = Hand::new(false);
    hand.click(hand.note_at(500.0, 64));
    let _ = hand.app.update(Message::Notes(NotesAct::ScrollTo(960.0)));
    let (from, to) = (Point::new(700.0, 150.0), Point::new(600.0, 210.0));
    for (tool, button) in [(Tool::Hand, mouse::Button::Left), (Tool::Hand, mouse::Button::Right), (Tool::Draw, mouse::Button::Middle)] {
        let _ = hand.app.update(Message::Notes(NotesAct::Tool(tool)));
        let (start, top, scale, height) = (hand.app.notes.from, hand.app.notes.top, hand.app.notes.scale, hand.app.notes.key_height);
        hand.press(button, from);
        hand.move_to(to);
        assert_eq!(hand.cursor(), mouse::Interaction::Grabbing);
        assert!((hand.app.notes.from - start - (100.0 / scale) as f64).abs() < 1.0);
        assert!((hand.app.notes.top - top - 60.0 / height).abs() < 0.01);
        hand.move_to(from);
        hand.release(button);
        assert!((hand.app.notes.from - start).abs() < 1.0);
    }
    assert_eq!(hand.notes().len(), 1);
}

#[test]
fn a_moved_view_does_not_jump_back_to_the_playhead() {
    let mut hand = Hand::new(true);
    hand.click(hand.song_at(100.0, 1, 0.5));
    let (lane, pattern) = (hand.app.project().lanes[1].id, hand.app.pattern);
    hand.app.edit("late clip", |p| p.add_clip(lane, 480_000, 3840, ClipSource::Pattern(pattern)));
    let tick = |hand: &mut Hand| (0..4).for_each(|_| {
        std::thread::sleep(std::time::Duration::from_millis(16));
        let _ = hand.app.update(Message::Tick);
    });
    let _ = hand.app.update(Message::SongMode(true));
    let far = |hand: &Hand| hand.app.lanes().away(hand.size);
    tick(&mut hand);
    let _ = hand.app.update(Message::Play);
    tick(&mut hand);
    assert!(hand.app.is_playing() && far(&hand).is_none());
    let _ = hand.app.update(Message::Song(SongAct::Tool(Tool::Hand)));
    for turn in 0..6 {
        hand.drag(Point::new(1100.0, 200.0), Point::new(200.0, 200.0));
        assert_eq!(far(&hand).is_some(), hand.song_at(hand.app.tick(), 0, 0.0).x < HEAD, "turn {turn}");
    }
    let from = hand.app.song.from;
    tick(&mut hand);
    assert_eq!(hand.app.song.from, from);
    let (button, at) = far(&hand).unwrap();
    assert!(button.x > HEAD && button.x < HEAD + 10.0 && (at - hand.app.tick()).abs() < 1.0);
    hand.move_to(button.center());
    assert_eq!(hand.cursor(), mouse::Interaction::Pointer);
    hand.click(button.center());
    assert!(far(&hand).is_none() && hand.app.song.follows && hand.app.song.from < 960.0);
    let _ = hand.app.update(Message::Song(SongAct::Seek(400_000.0)));
    tick(&mut hand);
    assert!(far(&hand).is_none() && hand.app.song.from > 300_000.0, "a chosen place is shown");
    let _ = hand.app.update(Message::Song(SongAct::ScrollTo(0.0)));
    tick(&mut hand);
    let (button, _) = far(&hand).unwrap();
    assert!(hand.app.song.from == 0.0 && button.x + button.width > hand.size.width - 10.0);
    let _ = hand.app.update(Message::Play);
    tick(&mut hand);
    let _ = hand.app.update(Message::Play);
    tick(&mut hand);
    assert_eq!(hand.app.song.from, 0.0, "starting does not move the view either");
}

#[test]
fn automation_is_added_from_an_empty_place_and_shaped() {
    let mut hand = Hand::new(true);
    let lane = hand.app.project().lanes[2].id;
    hand.right_click(hand.song_at(3840.0 * 2.4, 2, 0.5));
    let place = Some((lane, 7680));
    assert!(matches!(&hand.app.popup, Some((Popup::AddToSong(at), _)) if *at == place), "{:?}", hand.app.popup);
    let _ = hand.app.update(Message::OpenPopup(Popup::Automate(Goal::Song(place)), Point::ORIGIN));
    let track = hand.app.project().tracks[1].id;
    let volume = zestloops::params::track(track, "volume");
    let has = |app: &App, search: &str| app.param_groups(Goal::Song(place), search).iter().any(|g| g.rows.iter().any(|r| r.0 == volume));
    let name = hand.app.project().tracks[1].name.clone();
    assert!(has(&hand.app, &format!("{name} vol")) && !has(&hand.app, "no such control"));
    let _ = hand.app.update(Message::Motion(MotionAct::Put(Goal::Song(place), volume.clone())));
    let clip = hand.app.project().clips[0];
    assert_eq!((clip.lane, clip.start, clip.length), (lane, 7680, 15_360));
    assert_eq!((hand.app.dock, hand.app.project().lanes[2].name.as_str()), (Dock::Motion, format!("{name} Volume").as_str()));
    let ClipSource::Automation(id) = clip.source else { unreachable!() };
    let values = |hand: &Hand| {
        let points = &hand.app.project().automation(id).unwrap().points;
        let all = || points.iter().map(|p| p.value);
        (points.len(), all().fold(9.0, f32::min), all().fold(0.0, f32::max))
    };
    assert_eq!(values(&hand), (2, 1.0, 1.0));
    let _ = hand.app.update(Message::Motion(MotionAct::Form(id, Form::Wave)));
    assert_eq!(values(&hand), (33, 0.0, 1.0));
    for unit in [0.5, 0.4] {
        let _ = hand.app.update(Message::Motion(MotionAct::Low(id, unit)));
    }
    let _ = hand.app.update(Message::Motion(MotionAct::Done));
    let (count, low, high) = values(&hand);
    assert!(count == 33 && (low - 0.5).abs() < 0.001 && (high - 1.0).abs() < 0.001, "{low} {high}");
    let _ = hand.app.update(Message::Motion(MotionAct::High(id, 0.0)));
    let _ = hand.app.update(Message::Motion(MotionAct::Done));
    assert!(values(&hand).2 > values(&hand).1, "the shape is kept");
    let _ = hand.app.update(Message::Motion(MotionAct::Form(id, Form::Rise)));
    assert_eq!(values(&hand).0, 2);
    for left in [33, 33, 33, 2] {
        let _ = hand.app.update(Message::Undo);
        assert_eq!(values(&hand).0, left);
    }
    let _ = hand.app.update(Message::Automate(volume));
    assert_eq!((hand.app.project().clips.len(), hand.app.song.selected.clone()), (1, [clip.id].into()));
    let (lanes, pattern): (Vec<_>, _) = (hand.app.project().lanes.iter().map(|l| l.id).collect(), hand.app.pattern);
    hand.app.edit("patterns", |p| lanes.iter().for_each(|lane| _ = p.add_clip(*lane, 38_400, 3840, ClipSource::Pattern(pattern))));
    let _ = hand.app.update(Message::Automate(zestloops::params::track(track, "pan")));
    let clip = *hand.app.project().clips.last().unwrap();
    assert!(!lanes.contains(&clip.lane), "automation does not go between the patterns of a track");
    let row = lanes.len() as f32;
    let _ = hand.app.update(Message::Resized(iced::window::Id::unique(), Size::new(1500.0, 700.0)));
    hand.app.show_clip(clip.id);
    assert!(hand.app.song.top > 0.0 && hand.app.song.top <= row, "{}", hand.app.song.top);
}

#[test]
fn a_right_click_opens_the_menu_only_where_nothing_was_erased() {
    let mut hand = Hand::new(true);
    hand.click(hand.song_at(100.0, 0, 0.5));
    assert_eq!(hand.app.project().clips.len(), 1);
    hand.right_click(hand.song_at(100.0, 0, 0.5));
    assert!(hand.app.project().clips.is_empty() && hand.app.popup.is_none());
    hand.press(mouse::Button::Right, hand.song_at(9000.0, 1, 0.5));
    hand.move_to(hand.song_at(12_000.0, 1, 0.5));
    hand.release(mouse::Button::Right);
    assert!(hand.app.popup.is_none());
    for tool in [Tool::Draw, Tool::Select, Tool::Hand] {
        let _ = hand.app.update(Message::Song(SongAct::Tool(tool)));
        hand.right_click(hand.song_at(9000.0, 1, 0.5));
        assert!(matches!(hand.app.popup, Some((Popup::AddToSong(Some(_)), _))), "{tool:?}");
        let _ = hand.app.update(Message::ClosePopup);
    }
}

#[test]
fn an_automation_clip_and_its_track_are_opened() {
    let mut hand = Hand::new(true);
    let track = hand.app.project().tracks[1].id;
    let lanes: Vec<_> = hand.app.project().lanes.iter().map(|l| l.id).collect();
    let pattern = hand.app.pattern;
    let (id, clip) = hand.app.edit("automation", |p| {
        let id = p.add_automation("Kick volume", zestloops::params::track(track, "volume"), 0.5, 7680);
        p.add_clip(lanes[2], 0, 3840, ClipSource::Pattern(pattern));
        (id, p.add_clip(lanes[1], 0, 7680, ClipSource::Automation(id)))
    });
    hand.click(hand.song_at(3000.0, 1, 0.1));
    assert_eq!(hand.app.song.selected, [clip].into());
    assert_eq!(hand.app.dock, Dock::Notes, "one click selects only");
    hand.click(hand.song_at(3000.0, 1, 0.1));
    assert_eq!(hand.app.dock, Dock::Motion);
    assert_eq!(hand.app.chosen_automation().map(|(c, a)| (c.id, a.id)), Some((clip, id)));
    let points = vec![zestloops_model::Point { tick: 0, value: 1.0, curve: Curve::Linear }];
    let _ = hand.app.update(Message::Motion(MotionAct::Points(id, points.clone())));
    let _ = hand.app.update(Message::Motion(MotionAct::Done));
    assert_eq!(hand.app.project().automation(id).unwrap().points, points);
    hand.click(Point::new(40.0, hand.song_at(0.0, 2, 0.5).y));
    assert!(hand.app.song.selected.len() == 1 && hand.app.chosen_automation().is_none());
    let _ = hand.app.update(Message::Dock(Dock::Rack));
    hand.click(Point::new(40.0, hand.song_at(0.0, 1, 0.5).y));
    assert_eq!((hand.app.song.selected.clone(), hand.app.dock), ([clip].into(), Dock::Rack));
    hand.click(Point::new(40.0, hand.song_at(0.0, 1, 0.5).y));
    assert_eq!(hand.app.dock, Dock::Motion);
}

#[test]
fn what_is_inside_a_clip_is_moved_and_faded() {
    let mut hand = Hand::new(true);
    let (lane, other, master) =
        (hand.app.project().lanes[0].id, hand.app.project().lanes[1].id, hand.app.project().master().id);
    let sample = hand.app.edit("sample", |p| {
        let sample = p.add_sample("tone.wav".into());
        p.add_clip(lane, 0, 7680, ClipSource::audio(sample, master));
        sample
    });
    let path = std::env::temp_dir().join(format!("zestloops-mouse-{}.wav", std::process::id()));
    zestloops_audio::wav::write_all(&path, &[0.2; 480_000], &[0.2; 480_000], 48_000, zestloops_audio::wav::Depth::Sixteen).unwrap();
    let _ = hand.app.update(Message::SampleLoaded(zestloops::samples::load(sample, path.clone(), None)));
    std::fs::remove_file(path).unwrap();
    let pattern = hand.app.pattern;
    hand.app.edit("pattern", |p| p.add_clip(other, 0, 7680, ClipSource::Pattern(pattern)));
    let _ = hand.app.update(Message::Song(SongAct::Tool(Tool::Slip)));
    hand.drag(hand.song_at(3000.0, 1, 0.6), hand.song_at(3960.0, 1, 0.6));
    let length = hand.app.current_pattern().length();
    let clip = |hand: &Hand, row: usize| hand.app.project().clips[row];
    assert_eq!((clip(&hand, 1).start, clip(&hand, 1).offset), (0, length - 960));
    hand.drag(hand.song_at(3000.0, 0, 0.7), hand.song_at(1080.0, 0, 0.7));
    assert_eq!((clip(&hand, 0).start, clip(&hand, 0).offset, clip(&hand, 0).length), (0, 1920, 7680));
    let _ = hand.app.update(Message::Song(SongAct::Tool(Tool::Draw)));
    let top = |hand: &Hand, tick: f64| Point::new(hand.song_at(tick, 0, 0.0).x, RULER + 1.0 + 15.0 + 6.0);
    hand.drag(top(&hand, 0.0), top(&hand, 1920.0));
    hand.drag(top(&hand, 7670.0), top(&hand, 6720.0));
    let ClipSource::Audio { sound, .. } = clip(&hand, 0).source else { unreachable!() };
    assert!(sound.fade_in.abs_diff(1920) < 10 && sound.fade_out.abs_diff(960) < 10, "{sound:?}");
    assert_eq!((clip(&hand, 0).start, clip(&hand, 0).length), (0, 7680));
}

#[test]
fn locked_and_folded_tracks_keep_their_clips() {
    let mut hand = Hand::new(true);
    let lanes: Vec<_> = hand.app.project().lanes.iter().map(|l| l.id).collect();
    hand.click(hand.song_at(100.0, 1, 0.5));
    let _ = hand.app.update(Message::Song(SongAct::LockLane(lanes[1])));
    hand.right_click(hand.song_at(200.0, 1, 0.5));
    hand.drag(hand.song_at(200.0, 1, 0.5), hand.song_at(4040.0, 1, 0.5));
    hand.click(hand.song_at(9000.0, 1, 0.5));
    assert_eq!(hand.app.project().clips.len(), 1);
    assert_eq!(hand.app.project().clips[0].start, 0);
    let _ = hand.app.update(Message::Song(SongAct::NestLane(lanes[1])));
    hand.click(Point::new(12.0, hand.song_at(0.0, 0, 0.5).y));
    assert!(hand.app.project().lanes[0].folded);
    let shown = hand.app.lanes();
    assert!(shown.lanes.iter().all(|l| l.id != lanes[1]) && shown.clips.is_empty());
    hand.click(hand.song_at(100.0, 1, 0.5));
    assert_eq!(hand.app.project().clips[1].lane, lanes[2]);
}

#[test]
fn clips_snap_to_bars_after_a_meter_change() {
    let mut hand = Hand::new(true);
    let _ = hand.app.update(Message::Song(SongAct::Snap(Snap::Bar)));
    let _ = hand.app.update(Message::Song(SongAct::MeterAt(3840, Some(zestloops_model::Meter::new(3, 4)))));
    hand.click(hand.song_at(3840.0 + 2880.0 + 100.0, 0, 0.5));
    assert_eq!(hand.app.project().clips[0].start, 3840 + 2880);
    let meters = hand.app.project().meter_map();
    assert_eq!(meters.bar_number(3840.0 + 2880.0), 2);
    let _ = hand.app.update(Message::Song(SongAct::MeterAt(3840, None)));
    assert!(hand.app.project().meters.is_empty());
}

#[test]
fn automation_points_are_added_moved_bent_and_removed() {
    let mut hand = Hand::new(true);
    let track = hand.app.project().tracks[1].id;
    let _ = hand.app.update(Message::Automate(zestloops::params::track(track, "volume")));
    let _ = hand.app.update(Message::Song(SongAct::Snap(Snap::Step)));
    let row = 0;
    let points = |hand: &Hand| hand.app.project().automations[0].points.clone();
    assert_eq!(points(&hand).len(), 2);
    let middle = hand.song_at(7680.0, row, 0.75);
    hand.press(mouse::Button::Left, middle);
    hand.release(mouse::Button::Left);
    hand.press(mouse::Button::Left, middle);
    hand.release(mouse::Button::Left);
    assert_eq!(points(&hand).len(), 3);
    let made = points(&hand)[1];
    assert!((made.tick as i32 - 7680).abs() < 60 && made.value < 0.6, "{made:?}");
    hand.drag(hand.song_at(made.tick as f64, row, 0.75), hand.song_at(9600.0, row, 0.95));
    assert_eq!(points(&hand)[1].tick, 9600);
    assert!(points(&hand)[1].value < made.value);
    let (a, b) = (points(&hand)[0], points(&hand)[1]);
    let v = &hand.app.song;
    let body = (v.lane_height - 2.0 - 15.0) - 10.0;
    let unit = (a.value + b.value) / 2.0 / 1.25;
    let y = RULER + (row as f32 - v.top) * v.lane_height + 1.0 + 15.0 + 5.0 + (1.0 - unit) * body;
    let handle = Point::new(hand.song_at(4800.0, row, 0.0).x, y);
    hand.drag(handle, Point::new(handle.x, handle.y - 20.0));
    assert!(matches!(points(&hand)[0].curve, Curve::Bend(_)), "{:?}", points(&hand));
    hand.right_click(hand.song_at(9600.0, row, 0.95));
    assert_eq!(points(&hand).len(), 2);
    assert!(hand.app.project().clips.iter().all(|c| matches!(c.source, ClipSource::Automation(_))));
}

#[test]
fn a_patch_is_wired_with_the_mouse() {
    use zestloops::message::DeviceChoice;
    use zestloops::patch_view::{BoardState, Pick};
    use zestloops_model::patch::{PATCH_IN, PATCH_OUT};
    use zestloops_model::{Device, Patch, Wire};
    let mut app = App::boot(Options { silent: true, isolated: true, open: None }).0;
    let track = app.project().master().id;
    let _ = app.update(Message::Effect(track, DeviceChoice::Patch(false)));
    let slot = app.slot.unwrap();
    let patch = |app: &App| -> Patch {
        let Device::Patch(patch) = &app.project().slot(slot).unwrap().device else { panic!() };
        patch.clone()
    };
    let mut state = BoardState::default();
    let mut act = |app: &mut App, kind: &str, at: Point| {
        let bounds = Rectangle::new(ORIGIN, Size::new(900.0, 250.0));
        let position = at + iced::Vector::new(ORIGIN.x, ORIGIN.y);
        let event = match kind {
            "move" => mouse::Event::CursorMoved { position },
            "press" => mouse::Event::ButtonPressed(mouse::Button::Left),
            "menu" => mouse::Event::ButtonPressed(mouse::Button::Right),
            _ => mouse::Event::ButtonReleased(mouse::Button::Left),
        };
        let board = app.board(&patch(app), iced::Color::WHITE);
        let action = board.update(&mut state, &Event::Mouse(event), bounds, mouse::Cursor::Available(position));
        if let Some(message) = action.and_then(|a| a.into_inner().0) {
            let _ = app.update(message);
        }
    };
    let mut drag = |app: &mut App, from: (f32, f32), to: (f32, f32)| {
        act(app, "move", from.into());
        act(app, "press", from.into());
        act(app, "move", to.into());
        act(app, "release", to.into());
    };
    let wire = |from, to, key| Wire { from, to, key };
    let _ = app.update(Message::Patch(zestloops::message::PatchAct::Add(DeviceChoice::BuiltIn("compressor"), false)));
    let part = patch(&app).parts[0].clone();
    assert_eq!(patch(&app).wires, [wire(PATCH_IN, part.id, false), wire(part.id, PATCH_OUT, false)]);
    assert_eq!(app.pick, Pick::Part(part.id));
    let input = (72.0, 43.0);
    drag(&mut app, input, (part.at.0, part.at.1 + 46.0 * 0.75));
    assert!(patch(&app).wires.contains(&wire(PATCH_IN, part.id, true)));
    drag(&mut app, (part.at.0, part.at.1 + 46.0 * 0.3), (300.0, 200.0));
    assert_eq!(patch(&app).wires, [wire(part.id, PATCH_OUT, false), wire(PATCH_IN, part.id, true)]);
    drag(&mut app, (part.at.0 + 60.0, part.at.1 + 20.0), (part.at.0 + 90.0, part.at.1 + 80.0));
    assert_eq!(patch(&app).parts[0].at, (part.at.0 + 30.0, part.at.1 + 60.0));
    let undo = |app: &App| app.history.labels().0.len();
    let before = undo(&app);
    drag(&mut app, (part.at.0 + 30.0 + 134.0, part.at.1 + 60.0 + 23.0), (part.at.0 + 60.0, part.at.1 + 70.0));
    assert_eq!(undo(&app), before);
    assert!(app.toasts.is_empty());
    let _ = app.update(Message::Patch(zestloops::message::PatchAct::Remove));
    assert!(patch(&app).parts.is_empty() && patch(&app).wires.is_empty());
}

#[test]
fn notes_and_clips_pull_to_the_edges_of_others() {
    let mut hand = Hand::new(false);
    let (odd, pattern, channel) = (307, hand.app.pattern, hand.app.channel.unwrap());
    hand.app.history.edit("Add", |p| p.set_notes(pattern, channel, vec![Note::new(odd, 240, 64)]));
    let _ = hand.app.update(Message::Notes(NotesAct::Snap(Snap::Edges)));
    hand.click(hand.note_at(odd as f64 + 30.0, 67));
    assert_eq!(hand.notes().iter().filter(|n| n.start == odd).count(), 2);
    hand.drag(hand.note_at(odd as f64 + 60.0, 67), hand.note_at(odd as f64 + 330.0, 67));
    assert_eq!(hand.notes()[1].start, odd + 240, "the start meets the end of the other note");
    hand.drag(hand.note_at(odd as f64 + 300.0, 67), hand.note_at(odd as f64 + 811.0, 67));
    assert_eq!(hand.notes()[1].start, odd + 751, "no edge is near");

    let mut hand = Hand::new(true);
    let pattern = hand.app.pattern;
    let lane = |hand: &Hand, i: usize| hand.app.project().lanes[i].id;
    let add = |hand: &mut Hand, row: usize, start: u32, length: u32| {
        let lane = lane(hand, row);
        hand.app.history.edit("Add", |p| p.add_clip(lane, start, length, ClipSource::Pattern(pattern)))
    };
    add(&mut hand, 0, 1003, 2000);
    let moved = add(&mut hand, 1, 7000, 1500);
    let _ = hand.app.update(Message::Song(SongAct::Snap(Snap::Edges)));
    let _ = hand.app.update(Message::Song(SongAct::Tool(Tool::Select)));
    let start = |hand: &Hand| hand.app.project().clips.iter().find(|c| c.id == moved).unwrap().start;
    hand.drag(hand.song_at(7500.0, 1, 0.7), hand.song_at(3600.0, 1, 0.7));
    assert_eq!(start(&hand), 3003, "the start meets the end of the other clip");
    hand.drag(hand.song_at(3500.0, 1, 0.7), hand.song_at(2100.0, 1, 0.7));
    assert_eq!(start(&hand), 1503, "the end meets the end of the other clip");
}

#[test]
fn a_note_of_another_channel_is_moved_in_place() {
    let mut hand = Hand::new(false);
    let own = hand.app.channel.unwrap();
    let other = hand.app.project().channels[3].id;
    let pattern = hand.app.pattern;
    hand.app.history.edit("Add", |p| p.set_notes(pattern, other, vec![Note::new(960, 480, 62), Note::new(1920, 480, 65)]));
    hand.click(hand.note_at(1000.0, 62));
    assert_eq!((hand.app.channel, hand.notes().len()), (Some(own), 1), "drawing adds a note on top");
    let _ = hand.app.update(Message::Notes(NotesAct::Tool(Tool::Select)));
    let top = hand.app.notes.top;
    hand.drag(hand.note_at(2100.0, 65), hand.note_at(2580.0, 69));
    assert_eq!(hand.app.channel, Some(other));
    assert_eq!(hand.app.notes.top, top, "the view stays where it was");
    assert_eq!(hand.notes(), [Note::new(960, 480, 62), Note::new(2400, 480, 69)]);
    assert_eq!(hand.app.project().patterns[0].notes_of(own).len(), 1);
}

#[test]
fn chords_are_named_and_progressions_written() {
    let mut hand = Hand::new(false);
    let _ = hand.app.update(Message::Notes(NotesAct::Progression("1 5 6m 4")));
    let _ = hand.app.update(Message::Notes(NotesAct::Progression("1m b6 b3 b7")));
    let notes = hand.notes();
    assert_eq!((notes.len(), notes.iter().map(Note::end).max()), (24, Some(8 * 3840)));
    let named = |hand: &Hand| hand.app.roll(hand.app.current_channel().unwrap()).named;
    let pick = |hand: &mut Hand, bar: u32| {
        hand.app.notes.selected = notes.iter().filter(|n| n.start == bar * 3840).map(|n| (n.start, n.key)).collect();
    };
    pick(&mut hand, 2);
    assert!(named(&hand).unwrap().starts_with("Am"));
    pick(&mut hand, 4);
    assert!(named(&hand).unwrap().starts_with("Cm"));
    hand.app.notes.selected.clear();
    let _ = hand.app.update(Message::SeekPattern(3.0 * 3840.0 + 5.0));
    assert!(named(&hand).unwrap().starts_with('F'));
}

#[test]
fn a_clicked_clip_is_chosen_for_the_pencil() {
    let mut hand = Hand::new(true);
    let first = hand.app.pattern;
    hand.click(hand.song_at(10.0, 0, 0.5));
    let _ = hand.app.update(Message::AddPattern);
    let second = hand.app.pattern;
    hand.click(hand.song_at(3850.0, 1, 0.5));
    assert_eq!((hand.app.pattern, hand.app.song.brush), (second, ClipSource::Pattern(second)));
    hand.click(hand.song_at(1000.0, 0, 0.5));
    assert_eq!((hand.app.pattern, hand.app.song.brush), (first, ClipSource::Pattern(first)));
    hand.click(hand.song_at(7690.0, 0, 0.5));
    let clips = &hand.app.project().clips;
    assert_eq!(clips.iter().map(|c| c.source).collect::<Vec<_>>(), [first, second, first].map(ClipSource::Pattern));
}
