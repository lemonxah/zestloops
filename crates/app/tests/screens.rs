use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::widget::tree::Tag;
use iced::{Element, Point, Size, mouse};
use iced_runtime::user_interface::{Cache, UserInterface};
use iced_test::Simulator;
use zestloops::app::{App, Options};
use zestloops::browser::Tab;
use zestloops::drag::{DragAct, Load};
use zestloops::message::{BrowserAct, DeviceChoice, Dock, LaunchAct, Message, MotionAct, Naming, NotesAct, Popup, PresetChoice, SongAct};
use zestloops::pads::PadAct;
use zestloops::params;
use zestloops::record::Begins;
use zestloops_engine::PluginOwner;
use zestloops_engine::live::Taken;
use zestloops_model::note_tools::{NoteTool, Scale};
use zestloops_model::{ClipSource, Device, Meter, Note, NoteValue, Order, ParamOwner, Sound, Source};

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn drawn<'a>(size: Size, view: Element<'a, Message>) -> Simulator<'a, Message> {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    Simulator::with_size(iced::Settings::default(), size, view)
}

fn app() -> App {
    let mut app = App::boot(Options { silent: true, isolated: true, open: None }).0;
    let _ = app.update(Message::Resized(iced::window::Id::unique(), Size::new(1500.0, 920.0)));
    app
}

fn shoot(app: &App, name: &str) {
    let Some(folder) = std::env::var_os("ZESTLOOPS_SCREENS").map(PathBuf::from) else { return };
    let mut ui = drawn(app.size, app.view());
    let path = folder.join(name);
    let backend = std::env::var("ICED_TEST_BACKEND").unwrap_or_else(|_| "wgpu".into());
    let _ = std::fs::remove_file(folder.join(format!("{name}-{backend}.png")));
    let _ = std::fs::remove_file(folder.join(format!("{name}-tiny-skia.png")));
    ui.snapshot(&zestloops::theme::iced_theme()).unwrap().matches_image(path).unwrap();
}

fn tick(app: &mut App, times: usize) {
    for _ in 0..times {
        std::thread::sleep(Duration::from_millis(16));
        let _ = app.update(Message::Tick);
    }
}

fn demo(app: &mut App) {
    let channels: Vec<_> = app.project().channels.iter().map(|c| c.id).collect();
    for (i, every) in [(0usize, 4usize), (3, 2)] {
        let _ = app.update(Message::FillSteps(channels[i], every));
    }
    for step in [4, 12] {
        let _ = app.update(Message::Step(channels[1], step, true));
    }
    let _ = app.update(Message::StepsDone);
    let synth = channels[4];
    let _ = app.update(Message::Channel(synth));
    let chord = |start: u32, keys: &[u8]| keys.iter().map(|k| (Note::new(start, 900, *k), false)).collect::<Vec<_>>();
    let mut notes = chord(0, &[57, 60, 64]);
    notes.extend(chord(960, &[53, 57, 60]));
    notes.extend(chord(1920, &[48, 52, 55]));
    notes.extend(chord(2880, &[55, 59, 62]));
    let _ = app.update(Message::Notes(NotesAct::Put(notes)));
    let _ = app.update(Message::Notes(NotesAct::Done));
    let lanes: Vec<_> = app.project().lanes.iter().map(|l| l.id).collect();
    for bar in 0..8 {
        let _ = app.update(Message::Song(SongAct::Add { lane: lanes[0], start: bar * 3840 }));
        let _ = app.update(Message::Song(SongAct::Done));
    }
    let track = app.project().tracks[5].id;
    for kind in ["eq", "compressor", "reverb"] {
        let _ = app.update(Message::Effect(track, DeviceChoice::BuiltIn(kind)));
    }
    let volume = zestloops::params::track(track, "volume");
    let _ = app.update(Message::Automate(volume));
}

#[test]
fn every_view_can_be_drawn() {
    let mut app = app();
    shoot(&app, "01-start");
    demo(&mut app);
    for (dock, name) in [(Dock::Rack, "02-rack"), (Dock::Notes, "03-notes"), (Dock::Mixer, "04-mixer"), (Dock::Device, "05-eq")] {
        let _ = app.update(Message::Dock(dock));
        if dock == Dock::Notes {
            app.show_notes();
        }
        shoot(&app, name);
    }
    let synth = app.project().channels[4].id;
    let _ = app.update(Message::OpenChannel(synth));
    shoot(&app, "06-synth");
    let _ = app.update(Message::OpenPopup(Popup::Channel(synth), Point::new(400.0, 600.0)));
    shoot(&app, "07-menu");
    let _ = app.update(Message::OpenPopup(Popup::AddEffect(app.project().tracks[1].id), Point::new(1200.0, 500.0)));
    shoot(&app, "08-add-effect");
    for (popup, name) in [(Popup::File, "42-file"), (Popup::History, "43-history"), (Popup::Track(app.project().tracks[1].id), "44-track")] {
        let _ = app.update(Message::OpenPopup(popup, Point::new(20.0, 40.0)));
        shoot(&app, name);
    }
    let _ = app.update(Message::ClosePopup);
    for (message, name) in [(Message::ShowSettings, "09-settings"), (Message::ShowExport, "10-export"), (Message::ShowKeys, "11-keys"), (Message::ShowMidi, "41-midi"), (Message::CloseRequested(iced::window::Id::unique()), "12-unsaved")] {
        let _ = app.update(message);
        shoot(&app, name);
        let _ = app.update(Message::CloseDialog);
    }
}

#[test]
fn a_view_away_from_the_playhead_and_an_automation_clip() {
    let mut app = app();
    demo(&mut app);
    app.edit("markers", |p| [3840, 7680].into_iter().for_each(|tick| p.add_marker(tick)));
    let clip = app.project().clips.iter().find(|c| matches!(c.source, ClipSource::Automation(_))).unwrap().id;
    let _ = app.update(Message::Song(SongAct::Open(clip)));
    let _ = app.update(Message::Song(SongAct::ScrollTo(3360.0)));
    shoot(&app, "75-playhead-on-the-left");
    let mut ui = drawn(app.size, app.view());
    for text in ["Automation in the song", "Synth Volume", "Moves Volume of Synth, now 0.0 dB", "Show Synth"] {
        assert!(ui.find(text).is_ok(), "{text}");
    }
    drop(ui);
    let _ = app.update(Message::Song(SongAct::Seek(76_800.0)));
    let _ = app.update(Message::Song(SongAct::ScrollTo(0.0)));
    shoot(&app, "76-playhead-on-the-right");
}

#[test]
fn automation_is_added_with_the_mouse_alone() {
    let mut app = app();
    demo(&mut app);
    app.edit("no automation", |p| (0..p.automations.len()).for_each(|_| p.remove_automation(p.automations[0].id)));
    let click = |app: &mut App, text: &str| {
        let mut ui = drawn(app.size, app.view());
        ui.click(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        let messages: Vec<_> = ui.into_messages().collect();
        messages.into_iter().for_each(|m| _ = app.update(m));
    };
    let _ = app.update(Message::OpenPopup(Popup::AddToSong(None), Point::new(1300.0, 70.0)));
    click(&mut app, "Automation");
    assert!(matches!(app.popup, Some((Popup::Automate(_), at)) if at == Point::new(1300.0, 70.0)));
    let _ = app.update(Message::PluginSearch("master volume".into()));
    shoot(&app, "77-what-should-move");
    click(&mut app, "Volume");
    assert_eq!((app.dock, app.project().automations.len(), app.popup.is_none()), (Dock::Motion, 1, true));
    let mut ui = drawn(app.size, app.view());
    let below = ui.find("Automation in Pattern 1").unwrap().bounds();
    for x in 0..40 {
        ui.point_at(Point::new(below.x + x as f32 * 8.0, below.y - 45.0));
        ui.simulate(iced_test::simulator::click());
    }
    let mut forms: Vec<_> = ui.into_messages().filter_map(|m| if let Message::Motion(MotionAct::Form(id, form)) = m { Some((id, form)) } else { None }).collect();
    forms.dedup();
    assert_eq!(forms.iter().map(|f| f.1).collect::<Vec<_>>(), zestloops::automate::Form::ALL);
    let _ = app.update(Message::Motion(MotionAct::Form(forms[4].0, forms[4].1)));
    shoot(&app, "78-a-wave");
    for text in ["Lowest", "Highest", "-inf dB"] {
        assert!(drawn(app.size, app.view()).find(text).is_ok(), "{text}");
    }
}

#[test]
fn no_hover_label_covers_another() {
    let label = Tree::new(zestloops::kit::tip(iced::widget::space::horizontal(), "One")).tag;
    let mut app = app();
    demo(&mut app);
    let track = app.project().tracks[1].id;
    let _ = app.update(Message::Effect(track, DeviceChoice::BuiltIn("eq")));
    let channels: Vec<_> = app.project().channels.iter().map(|c| c.id).collect();
    for channel in [channels[0], channels[4]] {
        let _ = app.update(Message::Channel(channel));
        for dock in Dock::ALL {
            let _ = app.update(Message::Dock(dock));
            let (labels, most) = labels_inside(&Tree::new(app.view()), label);
            assert!(labels > 20, "{dock:?}: {labels}");
            assert_eq!(most, 1, "a label inside a label on {dock:?}");
        }
    }
}

fn labels_inside(tree: &Tree, label: Tag) -> (usize, usize) {
    let own = (tree.tag == label) as usize;
    let inner = tree.children.iter().map(|child| labels_inside(child, label));
    let (count, most) = inner.fold((0, 0), |a, b| (a.0 + b.0, a.1.max(b.1)));
    (count + own, most + own)
}

#[test]
fn a_narrow_window_keeps_everything_in_reach() {
    let mut app = app();
    demo(&mut app);
    let _ = app.update(Message::Resized(iced::window::Id::unique(), Size::new(960.0, 900.0)));
    for (dock, name) in [(Dock::Rack, "15-narrow-rack"), (Dock::Notes, "16-narrow-notes"), (Dock::Mixer, "17-narrow-mixer")] {
        let _ = app.update(Message::Dock(dock));
        shoot(&app, name);
    }
    let _ = app.update(Message::Resized(iced::window::Id::unique(), Size::new(760.0, 900.0)));
    let mut ui = drawn(app.size, app.view());
    for text in ["Song", "BPM", "Rack", "Device"] {
        let bounds = ui.find(text).unwrap().bounds();
        assert!(bounds.x + bounds.width <= 760.0 && bounds.height < 30.0, "{text}: {bounds:?}");
    }
}

#[test]
fn a_sample_and_an_equaliser_are_shown() {
    let mut app = app();
    let path = std::env::temp_dir().join(format!("zestloops-screen-{}.wav", std::process::id()));
    let wave: Vec<f32> = (0..30_000).map(|i| (i as f32 * 0.06).sin() * (1.0 - i as f32 / 30_000.0)).collect();
    zestloops_audio::wav::write_all(&path, &wave, &wave, 44_100, zestloops_audio::wav::Depth::Sixteen).unwrap();
    let task = app.update(Message::Browser(zestloops::message::BrowserAct::AddSample(path.clone())));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let mut messages = Vec::new();
    if let Some(mut stream) = iced_runtime::task::into_stream(task) {
        while let Some(action) = runtime.block_on(futures::StreamExt::next(&mut stream)) {
            if let iced_runtime::Action::Output(message) = action {
                messages.push(message);
            }
        }
    }
    for message in messages {
        let _ = app.update(message);
    }
    std::fs::remove_file(path).unwrap();
    let _ = app.update(Message::Dock(Dock::Device));
    shoot(&app, "18-sampler");
    let (sample, lane, other, master) =
        (app.project().samples[0].id, app.project().lanes[1].id, app.project().lanes[2].id, app.project().master().id);
    app.edit("clip", |p| {
        let sound = Sound { fade_in: 960, fade_out: 1920, reverse: true, beats: 8, ..Sound::default() };
        p.add_clip(lane, 3840, 7680, ClipSource::Audio { sample, track: master, gain: 1.0, sound });
        p.add_clip(other, 0, 1300, ClipSource::audio(sample, master));
        p.add_marker(0);
        p.add_marker(3840);
        p.add_marker(15_360);
    });
    let clip = app.project().clips[0].id;
    let _ = app.update(Message::Song(SongAct::Open(clip)));
    shoot(&app, "23-audio-clip");
    let track = app.project().tracks[1].id;
    let _ = app.update(Message::Effect(track, DeviceChoice::BuiltIn("eq")));
    let _ = app.update(Message::Dock(Dock::Device));
    shoot(&app, "19-equaliser");
}

#[test]
fn playing_moves_the_position_and_makes_sound() {
    let mut app = app();
    demo(&mut app);
    let _ = app.update(Message::SongMode(false));
    let _ = app.update(Message::Play);
    tick(&mut app, 25);
    assert!(app.is_playing() && app.tick() > 100.0, "at {}", app.tick());
    let master = app.project().master().id;
    assert!(app.level(zestloops::app::MeterKey::Track(master)).0 > 0.001);
    shoot(&app, "13-playing");
    let _ = app.update(Message::Play);
    tick(&mut app, 5);
    assert!(!app.is_playing());
    assert_eq!(app.tick(), 0.0);
}

#[test]
fn undo_takes_back_one_action_at_a_time() {
    let mut app = app();
    let before = app.project().clone();
    let kick = app.project().channels[0].id;
    for step in 0..4 {
        let _ = app.update(Message::Step(kick, step, true));
    }
    let _ = app.update(Message::StepsDone);
    let volume = zestloops::params::channel_mix(kick, "volume");
    for value in [0.5, 0.4, 0.3] {
        let _ = app.update(Message::Param(volume.clone(), value));
    }
    let _ = app.update(Message::ParamDone);
    assert_eq!(app.project().channels[0].volume, 0.3);
    let _ = app.update(Message::Undo);
    assert_eq!(app.project().channels[0].volume, before.channels[0].volume);
    assert_eq!(app.current_pattern().notes_of(kick).len(), 4);
    let _ = app.update(Message::Undo);
    assert_eq!(**app.project(), *before);
    let _ = app.update(Message::Redo);
    assert_eq!(app.current_pattern().notes_of(kick).len(), 4);
}

#[test]
fn a_clip_can_be_made_unique_and_split() {
    let mut app = app();
    demo(&mut app);
    let clip = app.project().clips[0];
    let count = app.project().patterns.len();
    let _ = app.update(Message::Song(SongAct::MakeUnique(clip.id)));
    assert_eq!(app.project().patterns.len(), count + 1);
    assert_ne!(app.project().clips[0].source, clip.source);
    assert!(matches!(app.song.brush, ClipSource::Pattern(id) if id == app.pattern));
    let clips = app.project().clips.len();
    let _ = app.update(Message::Song(SongAct::Split(clip.id, 960)));
    assert_eq!(app.project().clips.len(), clips + 1);
}

#[test]
fn removing_things_keeps_the_selection_valid() {
    let mut app = app();
    demo(&mut app);
    while !app.project().channels.is_empty() {
        let id = app.project().channels[0].id;
        let _ = app.update(Message::RemoveChannel(id));
        let _ = app.view();
    }
    assert_eq!(app.channel, None);
    for dock in [Dock::Rack, Dock::Notes, Dock::Mixer, Dock::Device] {
        let _ = app.update(Message::Dock(dock));
        shoot(&app, "14-no-channels");
    }
    while app.project().tracks.len() > 1 {
        let id = app.project().tracks[1].id;
        let _ = app.update(Message::RemoveTrack(id));
    }
    assert_eq!(app.track, app.project().master().id);
    let pattern = app.pattern;
    let _ = app.update(Message::RemovePattern(pattern));
    assert!(app.project().pattern(app.pattern).is_some());
    assert!(app.project().channels.iter().all(|c| matches!(c.device, Device::BuiltIn { .. })));
}

#[test]
fn note_tools_change_the_notes_and_can_be_undone() {
    let mut app = app();
    demo(&mut app);
    let _ = app.update(Message::Dock(Dock::Notes));
    let synth = app.project().channels[4].id;
    let keys = |app: &App| app.current_pattern().notes_of(synth).iter().map(|n| (n.start, n.key)).collect::<Vec<_>>();
    let before = keys(&app);
    let _ = app.update(Message::Notes(NotesAct::Apply(NoteTool::IntoScale)));
    assert_eq!(keys(&app), before);
    assert!(app.toasts.iter().any(|t| t.is_error));
    app.toasts.clear();
    let _ = app.update(Message::Notes(NotesAct::Apply(NoteTool::ArpeggioUp)));
    assert_eq!(keys(&app)[..5], [(0, 57), (240, 60), (480, 64), (720, 57), (960, 53)]);
    let _ = app.update(Message::Undo);
    assert_eq!(keys(&app), before);
    let _ = app.update(Message::Notes(NotesAct::Root(2)));
    let _ = app.update(Message::Notes(NotesAct::Scale(Scale::Major)));
    let _ = app.update(Message::Notes(NotesAct::Apply(NoteTool::IntoScale)));
    assert!(keys(&app).iter().all(|n| Scale::Major.contains(2, n.1)));
    let _ = app.update(Message::Notes(NotesAct::NextProperty));
    shoot(&app, "20-scale-and-pan");
    let _ = app.update(Message::OpenPopup(Popup::NoteTools, Point::new(900.0, 460.0)));
    shoot(&app, "21-note-tools");
}

#[test]
fn presets_are_chosen_saved_and_deleted() {
    let mut app = app();
    let synth = app.project().channels[4].id;
    let owner = PluginOwner::Channel(synth);
    let _ = app.update(Message::OpenChannel(synth));
    let params = |app: &App| match &app.project().channel(synth).unwrap().device {
        Device::BuiltIn { params, .. } => params.clone(),
        _ => unreachable!(),
    };
    let first = params(&app);
    let _ = app.update(Message::Preset(owner, PresetChoice::Factory(3)));
    let chosen = params(&app);
    assert_ne!(chosen, first);
    let _ = app.update(Message::Rename(Naming::Preset(owner)));
    let _ = app.update(Message::Text("My line".into()));
    let _ = app.update(Message::Submit);
    assert_eq!(app.own_presets("synth"), ["My line"]);
    let _ = app.update(Message::Preset(owner, PresetChoice::Factory(0)));
    assert_ne!(params(&app), chosen);
    let _ = app.update(Message::OpenPopup(Popup::Presets(owner), Point::new(1300.0, 480.0)));
    shoot(&app, "22-presets");
    let _ = app.update(Message::Preset(owner, PresetChoice::Own("My line".into())));
    assert_eq!(params(&app), chosen);
    let _ = app.update(Message::RemovePreset(owner, "My line".into()));
    assert!(app.own_presets("synth").is_empty());
}

#[test]
fn a_loop_is_sliced_into_notes() {
    let mut app = app();
    let path = std::env::temp_dir().join(format!("zestloops-loop-{}.wav", std::process::id()));
    let hit = |i: usize| (i as f32 * (0.05 + (i / 11_025) as f32 * 0.05)).sin() * (-((i % 11_025) as f32) / 1800.0).exp();
    let wave: Vec<f32> = (0..88_200).map(hit).collect();
    zestloops_audio::wav::write_all(&path, &wave, &wave, 44_100, zestloops_audio::wav::Depth::Sixteen).unwrap();
    let loaded = zestloops::samples::load(app.project().samples.first().map_or(zestloops_model::SampleId(0), |s| s.id), path.clone(), None);
    let _ = app.update(Message::Browser(zestloops::message::BrowserAct::AddSample(path.clone())));
    std::fs::remove_file(path).unwrap();
    let id = app.project().samples[0].id;
    let loaded = zestloops::samples::Loaded { id, ..loaded.unwrap() };
    let _ = app.update(Message::SampleLoaded(Ok(loaded)));
    let channel = app.channel.unwrap();
    let _ = app.update(Message::Instrument(Some(channel), DeviceChoice::BuiltIn("slicer")));
    assert!(matches!(&app.project().channel(channel).unwrap().device, Device::BuiltIn { sample: Some(kept), .. } if *kept == id));
    let _ = app.update(Message::WriteSlices(channel));
    let notes = app.current_pattern().notes_of(channel).to_vec();
    assert_eq!(notes.len(), 8, "{notes:?}");
    assert!(notes.iter().enumerate().all(|(i, n)| n.start.abs_diff(i as u32 * 480) < 3 && n.key == 60 + i as u8), "{notes:?}");
    let _ = app.update(Message::OpenChannel(channel));
    shoot(&app, "24-slicer");
}

#[test]
fn new_instruments_and_slides_are_shown() {
    let mut app = app();
    let channel = app.project().channels[4].id;
    let _ = app.update(Message::Instrument(Some(channel), DeviceChoice::BuiltIn("fm")));
    let _ = app.update(Message::OpenChannel(channel));
    shoot(&app, "25-fm");
    let slide = Note { slide: true, ..Note::new(960, 960, 67) };
    let notes = vec![(Note::new(0, 1920, 60), false), (slide, true)];
    let _ = app.update(Message::OpenNotes(channel));
    let _ = app.update(Message::Notes(NotesAct::Put(notes)));
    let _ = app.update(Message::Notes(NotesAct::Done));
    shoot(&app, "26-slide");
    let _ = app.update(Message::Notes(NotesAct::Slide));
    assert!(!app.current_pattern().notes_of(channel)[1].slide);
    let hat = app.project().channels[3].id;
    let _ = app.update(Message::Dock(Dock::Rack));
    let _ = app.update(Message::OpenPopup(Popup::Channel(hat), iced::Point::new(400.0, 500.0)));
    shoot(&app, "27-channel-menu");
    let _ = app.update(Message::OpenPopup(Popup::CutGroup(hat), iced::Point::new(400.0, 500.0)));
    shoot(&app, "28-cut-group");
    let _ = app.update(Message::CutGroup(hat, 2));
    let _ = app.update(Message::PlayAlso(hat, channel));
    let known = app.project().channel(hat).unwrap();
    assert_eq!((known.cut, known.also.as_slice()), (2, [channel].as_slice()));
    let _ = app.update(Message::RemoveChannel(channel));
    assert!(app.project().channel(hat).unwrap().also.is_empty());
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../dsp/tests/tone.sf2");
    let _ = app.update(Message::Browser(zestloops::message::BrowserAct::AddSample(path.into())));
    let id = app.project().samples[0].id;
    let _ = app.update(Message::SampleLoaded(zestloops::samples::load(id, path.into(), None)));
    let _ = app.update(Message::Dock(Dock::Device));
    shoot(&app, "29-soundfont");
    let track = app.project().tracks[1].id;
    let _ = app.update(Message::Effect(track, DeviceChoice::BuiltIn("steps")));
    shoot(&app, "30-step-gate");
}

#[test]
fn channels_play_arpeggios_and_echoes() {
    let mut app = app();
    demo(&mut app);
    let synth = app.project().channels[4].id;
    let _ = app.update(Message::OpenChannel(synth));
    for (name, value) in [("arp", 3.0), ("arp_step", 2.0), ("arp_octaves", 2.0), ("echo", 4.0), ("echo_keys", 12.0), ("swing", 0.5)] {
        let _ = app.update(Message::Param(zestloops::params::channel_mix(synth, name), value));
    }
    let _ = app.update(Message::ParamDone);
    let _ = app.update(Message::PlayingPage(true));
    let channel = app.project().channel(synth).unwrap();
    assert_eq!((channel.arp.order, channel.arp.step, channel.arp.octaves), (Order::UpDown, 120, 2));
    assert_eq!((channel.echo.count, channel.echo.keys, channel.swing), (4, 12, 0.5));
    shoot(&app, "31-player");
    let hat = app.project().channels[3].id;
    let _ = app.update(Message::Dock(Dock::Rack));
    let _ = app.update(Message::Spread(hat, 5));
    assert_eq!(app.current_pattern().notes_of(hat).len(), 5);
    let _ = app.update(Message::RandomLevels(hat));
    assert!(app.current_pattern().notes_of(hat).iter().all(|n| (0.4..=1.0).contains(&n.velocity)));
    let _ = app.update(Message::RandomSteps(hat, 0.7));
    assert!(app.current_pattern().notes_of(hat).len() > 5);
    let _ = app.update(Message::Rename(Naming::Group(hat)));
    let _ = app.update(Message::Text("Drums".into()));
    let _ = app.update(Message::Submit);
    assert_eq!(app.groups(), ["Drums"]);
    let _ = app.update(Message::OpenPopup(Popup::Fill(hat), Point::new(400.0, 400.0)));
    shoot(&app, "32-fill");
    let _ = app.update(Message::ClosePopup);
    let _ = app.update(Message::ShowGroup(Some("Drums".into())));
    shoot(&app, "33-group");
}

#[test]
fn controls_are_modulated_and_automated_in_a_pattern() {
    let mut app = app();
    demo(&mut app);
    let synth = app.project().channels[4].id;
    let cutoff = zestloops::params::target(ParamOwner::Channel(synth), "cutoff");
    let volume = zestloops::params::track(app.project().tracks[1].id, "volume");
    let _ = app.update(Message::Motion(MotionAct::Add(cutoff.clone())));
    let _ = app.update(Message::Motion(MotionAct::Add(volume)));
    let ids: Vec<_> = app.project().modulators.iter().map(|m| m.id).collect();
    let follow = Source::Follow { track: app.project().tracks[2].id, attack: 0.01, release: 0.2 };
    let _ = app.update(Message::Motion(MotionAct::Source(ids[1], follow)));
    for (id, name, value) in [(ids[0], "quarters", 2.0), (ids[0], "depth", -60.0), (ids[1], "release", 400.0)] {
        let _ = app.update(Message::Param(zestloops::params::target(ParamOwner::Modulator(id), name), value));
    }
    let _ = app.update(Message::ParamDone);
    let _ = app.update(Message::Motion(MotionAct::Add(zestloops::params::track(app.project().tracks[2].id, "pan"))));
    let third = app.project().modulators[2].id;
    let note = Source::Note { channel: synth, value: NoteValue::X, glide: 0.0 };
    let _ = app.update(Message::Motion(MotionAct::Source(third, note)));
    let _ = app.update(Message::Param(zestloops::params::target(ParamOwner::Modulator(third), "glide"), 80.0));
    let _ = app.update(Message::ParamDone);
    assert!(matches!(app.project().modulators[2].source, Source::Note { glide, .. } if (glide - 0.08).abs() < 1e-6));
    assert_eq!(app.project().modulators[0].depth, -0.6);
    assert!(matches!(app.project().modulators[1].source, Source::Follow { release, .. } if (release - 0.4).abs() < 1e-6));
    let _ = app.update(Message::Motion(MotionAct::AddMove(cutoff.clone())));
    let _ = app.update(Message::Motion(MotionAct::AddMove(cutoff.clone())));
    assert_eq!(app.current_pattern().moves.len(), 1);
    let id = app.current_pattern().moves[0].id;
    let mut points = app.current_pattern().moves[0].points.clone();
    points[0].value = 200.0;
    points.last_mut().unwrap().value = 12_000.0;
    let _ = app.update(Message::Motion(MotionAct::Points(id, points)));
    let _ = app.update(Message::Motion(MotionAct::Done));
    shoot(&app, "34-motion");
    let _ = app.update(Message::SongMode(false));
    let _ = app.update(Message::Play);
    tick(&mut app, 25);
    let shown = app.shown(&cutoff).unwrap().value;
    assert!(shown > 200.0 && shown < 12_000.0, "{shown}");
    let _ = app.update(Message::Play);
    let _ = app.update(Message::Motion(MotionAct::RemoveMove(id)));
    let _ = app.update(Message::Motion(MotionAct::Remove(ids[0])));
    assert!(app.current_pattern().moves.is_empty() && app.project().modulators.len() == 2);
}

#[test]
fn a_song_has_arrangements_meters_and_grouped_tracks() {
    let mut app = app();
    demo(&mut app);
    let song = |app: &mut App, act: SongAct| _ = app.update(Message::Song(act));
    let lanes: Vec<_> = app.project().lanes.iter().map(|l| l.id).collect();
    song(&mut app, SongAct::MeterAt(7680, Some(Meter::new(3, 4))));
    song(&mut app, SongAct::MeterAt(7680 + 2880 * 2, Some(Meter::new(7, 8))));
    song(&mut app, SongAct::NestLane(lanes[1]));
    song(&mut app, SongAct::NestLane(lanes[2]));
    song(&mut app, SongAct::LockLane(lanes[2]));
    shoot(&app, "35-meters");
    let clips = app.project().clips.len();
    song(&mut app, SongAct::AddArrangement(false));
    assert!(app.project().clips.is_empty() && app.project().arrangements.len() == 1);
    let _ = app.update(Message::Rename(Naming::Arrangement));
    let _ = app.update(Message::Text("Short version".into()));
    let _ = app.update(Message::Submit);
    assert_eq!(app.project().arrangement, "Short version");
    let _ = app.update(Message::OpenPopup(Popup::Arrangement, Point::new(300.0, 90.0)));
    shoot(&app, "36-arrangements");
    let first = app.project().arrangements[0].name.clone();
    song(&mut app, SongAct::Arrangement(first));
    assert_eq!(app.project().clips.len(), clips);
    let _ = app.update(Message::OpenPopup(Popup::Ruler(3840), Point::new(500.0, 90.0)));
    shoot(&app, "37-ruler-menu");
    let _ = app.update(Message::ClosePopup);
    song(&mut app, SongAct::Crossfade);
    assert!(app.project().crossfade);
}

#[test]
fn the_sound_is_analysed() {
    let mut app = app();
    demo(&mut app);
    let _ = app.update(Message::SongMode(false));
    let track = app.project().tracks[5].id;
    let _ = app.update(Message::Track(track));
    let _ = app.update(Message::Dock(Dock::Analysis));
    let _ = app.update(Message::Play);
    tick(&mut app, 60);
    assert!(app.analyser.on_focus);
    assert!(app.analyser.levels.iter().any(|l| *l > -50.0));
    assert!(app.analyser.reading.short > -60.0 && app.analyser.reading.peak < 6.0, "{:?}", app.analyser.reading);
    shoot(&app, "39-analysis");
    let eq = app.project().track(track).unwrap().slots[0].id;
    let _ = app.update(Message::OpenSlot(eq));
    tick(&mut app, 20);
    assert!(app.shows_equaliser() && app.levels_behind(PluginOwner::Slot(eq)).is_some());
    shoot(&app, "40-equaliser-spectrum");
    let _ = app.update(Message::RestartLoudness);
    assert!(app.analyser.reading.whole < -90.0);
}

#[test]
fn a_send_can_come_before_the_fader() {
    let mut app = app();
    let (from, to) = (app.project().tracks[1].id, app.project().tracks[2].id);
    let _ = app.update(Message::ToggleSend(from, to));
    let _ = app.update(Message::SendBefore(from, to));
    assert!(app.project().track(from).unwrap().sends.iter().any(|s| s.to == to && s.before));
    let _ = app.update(Message::Track(from));
    let _ = app.update(Message::Dock(Dock::Mixer));
    shoot(&app, "38-pre-fader");
}

#[test]
fn clips_are_launched_and_the_performance_is_kept() {
    let mut app = app();
    demo(&mut app);
    let (one, two) = (app.project().lanes[0].id, app.project().lanes[2].id);
    let pattern = ClipSource::Pattern(app.pattern);
    let ids = app.edit("clips", |p| {
        p.clips.retain(|c| c.lane == one && c.start < 7680);
        [p.clips[0].id, p.clips[1].id, p.add_clip(two, 0, 960, pattern)]
    });
    let before = app.project().clips.clone();
    let _ = app.update(Message::Song(SongAct::Tool(zestloops::message::Tool::Launch)));
    let _ = app.update(Message::Launch(LaunchAct::Keep));
    let _ = app.update(Message::Launch(LaunchAct::Snap(zestloops::message::Snap::Beat)));
    let _ = app.update(Message::Launch(LaunchAct::Clip(ids[2])));
    assert!(app.is_playing() && app.launches.on);
    tick(&mut app, 20);
    let master = zestloops::app::MeterKey::Track(app.project().master().id);
    assert!(app.level(master).0 > 0.001);
    let _ = app.update(Message::Launch(LaunchAct::Clip(ids[0])));
    assert_eq!(app.launch_looks().len(), 2);
    assert!(app.launch_looks().contains(&(ids[0], zestloops::launch::LaunchLook::Waiting)));
    tick(&mut app, 45);
    let _ = app.update(Message::Launch(LaunchAct::Clip(ids[1])));
    let _ = app.update(Message::Launch(LaunchAct::StopLane(two)));
    shoot(&app, "45-launch");
    tick(&mut app, 60);
    let looks = app.launch_looks();
    assert!(matches!(looks[..], [(id, zestloops::launch::LaunchLook::Playing(_))] if id == ids[1]), "{looks:?}");
    let _ = app.update(Message::Play);
    assert!(!app.launches.on && !app.is_playing());
    assert_eq!(app.project().clips, before);
    let kept = app.project().arrangements.last().unwrap();
    assert_eq!(kept.name, "Performance 1");
    let on = |lane| kept.clips.iter().filter(|c| c.lane == lane).map(|c| (c.start, c.length)).collect::<Vec<_>>();
    let (short, long) = (on(two), on(one));
    assert!(short.len() >= 2 && short.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0), "{short:?}");
    assert!(long.len() == 2 && long[0].0 % 960 == 0 && long[0].0 + long[0].1 == long[1].0, "{long:?}");
    let _ = app.update(Message::Launch(LaunchAct::Pads));
    assert_eq!(app.press_pad(37).map(|m| format!("{m:?}")), Some(format!("{:?}", Message::Launch(LaunchAct::Clip(ids[1])))));
    assert!(app.press_pad(10).is_none());
}

#[test]
fn pages_open_in_their_own_windows() {
    let mut app = app();
    demo(&mut app);
    let _ = app.open_windows();
    let main = app.windows.main.unwrap();
    let _ = app.update(Message::Dock(Dock::Mixer));
    let _ = app.update(Message::InWindow(main, Box::new(Message::Detach(Dock::Mixer))));
    let page = app.windows.pages[0];
    assert!(page.page == Dock::Mixer && app.dock == Dock::Rack && app.shows(Dock::Mixer));
    assert_eq!(app.window_title(page.id), "Mixer - Untitled - ZestLoops");
    let _ = app.update(Message::Resized(page.id, Size::new(900.0, 420.0)));
    assert_eq!((app.size.width, app.settings.pages[0].width), (1500.0, 900.0));
    let mut later = self::app();
    later.settings.pages = vec![zestloops::windows::PageSize { page: Dock::Rack, width: 700.0, height: 400.0 }];
    let _ = later.open_windows();
    assert!(later.dock != Dock::Rack && later.shows(Dock::Rack), "a page is not shown twice after a restart");
    let _ = app.update(Message::Dock(Dock::Mixer));
    assert_eq!(app.dock, Dock::Rack);
    let _ = app.update(Message::InWindow(page.id, Box::new(Message::OpenPopup(Popup::Pattern, Point::new(880.0, 400.0)))));
    assert_eq!(app.current_size().width, 900.0);
    shoot(&app, "54-mixer-detached");
    let Some(folder) = std::env::var_os("ZESTLOOPS_SCREENS").map(PathBuf::from) else {
        let _ = app.window_view(page.id);
        return close(app, page.id);
    };
    let path = folder.join("55-mixer-window");
    let _ = std::fs::remove_file(folder.join("55-mixer-window-tiny-skia.png"));
    let mut ui = drawn(app.windows.pages[0].size, app.window_view(page.id));
    ui.snapshot(&zestloops::theme::iced_theme()).unwrap().matches_image(path).unwrap();
    drop(ui);
    close(app, page.id);
}

fn close(mut app: App, page: iced::window::Id) {
    let _ = app.update(Message::CloseRequested(page));
    assert!(app.windows.pages.is_empty() && app.settings.pages.is_empty() && app.popup.is_none());
    assert_eq!(app.dock, Dock::Mixer);
    assert!(app.dialog.is_none());
    let _ = app.update(Message::CloseRequested(app.windows.main.unwrap()));
    assert!(app.dialog.is_some());
}

fn drag(app: &mut App, from: &str, to: Point) {
    let start = middle_of(app, from);
    let backend = std::env::var("ICED_TEST_BACKEND").ok();
    let turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let renderer = iced::Renderer::new(iced::Font::with_name("Fira Sans"), iced::Pixels(16.0), backend.as_deref());
    let mut renderer = futures::executor::block_on(renderer).unwrap();
    drop(turn);
    let mut cache = Cache::default();
    let moved = |position| iced::Event::Mouse(mouse::Event::CursorMoved { position });
    let near = Point::new(start.x + 20.0, start.y + 4.0);
    let events = [
        (start, moved(start)),
        (start, iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))),
        (near, moved(near)),
        (to, moved(to)),
        (to, iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))),
    ];
    let mut was_picked_up = false;
    for (at, event) in events {
        let mut messages = Vec::new();
        let mut ui = UserInterface::build(app.view(), app.size, cache, &mut renderer);
        let _ = ui.update(&[event], mouse::Cursor::Available(at), &mut renderer, &mut iced::advanced::clipboard::Null, &mut messages);
        cache = ui.into_cache();
        messages.into_iter().for_each(|m| _ = app.update(m));
        was_picked_up |= app.dragged.is_some();
    }
    assert!(was_picked_up && app.dragged.is_none(), "{from} was not picked up");
}

fn middle_of(app: &App, text: &str) -> Point {
    let mut ui = drawn(app.size, app.view());
    ui.find(text).unwrap().visible_bounds().unwrap().center()
}

#[test]
fn the_wheel_moves_the_mixer_sideways() {
    let mut app = app();
    (0..30).for_each(|_| _ = app.update(Message::AddTrack));
    let _ = app.update(Message::Dock(Dock::Mixer));
    let name = app.project().tracks[3].name.clone();
    let at = middle_of(&app, &name);
    let mut ui = drawn(app.size, app.view());
    ui.point_at(at);
    ui.simulate([iced::Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Lines { x: 0.0, y: -2.0 } })]);
    let now = ui.find(name.as_str()).unwrap().visible_bounds().unwrap().center();
    assert!((at.x - now.x - 120.0).abs() < 1.0, "{at} {now}");
}

#[test]
fn devices_and_patterns_are_dragged_from_the_browser() {
    let mut app = app();
    demo(&mut app);
    let _ = app.update(Message::Browser(BrowserAct::Tab(Tab::Instruments)));
    let count = app.project().channels.len();
    let first = app.project().channels[0].clone();
    let _ = app.update(Message::Dock(Dock::Rack));
    let on_first = middle_of(&app, &first.name);
    drag(&mut app, "FM Synth", on_first);
    let device = |app: &App, at: usize| params::device_name(&app.project().channels[at].device).to_string();
    assert_eq!((app.project().channels.len(), device(&app, 0)), (count, "FM Synth".into()));
    let _ = app.update(Message::Dock(Dock::Rack));
    let below = middle_of(&app, "Add channel");
    drag(&mut app, "MIDI Out", below);
    assert_eq!((app.project().channels.len(), device(&app, count)), (count + 1, "MIDI Out".into()));
    let _ = app.update(Message::Dock(Dock::Mixer));
    let _ = app.update(Message::Browser(BrowserAct::Tab(Tab::Effects)));
    let _ = app.update(Message::Browser(BrowserAct::Favourite("device:flanger".into())));
    let _ = app.update(Message::Browser(BrowserAct::Search("flang".into())));
    let track = app.project().tracks[2].clone();
    let on_track = middle_of(&app, &track.name);
    drag(&mut app, "Flanger", on_track);
    let slots = &app.project().track(track.id).unwrap().slots;
    assert_eq!(params::device_name(&slots.last().unwrap().device), "Flanger");
    let _ = app.update(Message::Browser(BrowserAct::Search(String::new())));
    let _ = app.update(Message::Browser(BrowserAct::Tab(Tab::Project)));
    let name = app.current_pattern().name.clone();
    let clips = app.project().clips.len();
    let to = Point::new(1000.0, 200.0);
    drag(&mut app, &name, to);
    assert_eq!(app.project().clips.len(), clips + 1);
    let clip = *app.project().clips.last().unwrap();
    assert!(clip.start > 0 && clip.start.is_multiple_of(app.project().meter.ticks_per_bar()), "{clip:?}");
    drag(&mut app, &name, Point::new(60.0, 500.0));
    assert_eq!(app.project().clips.len(), clips + 1);
    let _ = app.update(Message::Browser(BrowserAct::Tab(Tab::Effects)));
    let _ = app.update(Message::Drag(DragAct::Start(Load::Device(DeviceChoice::BuiltIn("flanger"), false), "Flanger".into())));
    let _ = app.update(Message::Dock(Dock::Mixer));
    tick(&mut app, 2);
    shoot(&app, "56-dragging");
}

#[test]
fn muted_and_repeated_steps_and_what_was_played() {
    let mut app = app();
    demo(&mut app);
    let channels: Vec<_> = app.project().channels.iter().map(|c| c.id).collect();
    let _ = app.update(Message::RepeatSteps(channels[1], Some(6)));
    let _ = app.update(Message::RepeatSteps(channels[3], Some(3)));
    let pattern = app.current_pattern().clone();
    let steps = |notes: Vec<Note>| notes.iter().map(|n| n.start / 240).collect::<Vec<_>>();
    assert_eq!((steps(pattern.played(channels[1])), pattern.repeat_of(channels[3])), (vec![4, 10], 3));
    let _ = app.update(Message::Channel(channels[3]));
    let _ = app.update(Message::Dock(Dock::Rack));
    shoot(&app, "57-repeats");
    let _ = app.update(Message::Step(channels[1], 4, false));
    assert!(app.current_pattern().played(channels[1]).is_empty());
    let _ = app.update(Message::WritePlayed);
    let count = app.project().patterns.len();
    let taken = |key: u8, on: bool, seconds: f64| Taken { channel: 0, recording: false, key, velocity: 0.7, on, tick: seconds * 1920.0, seconds, running: true };
    for (key, from, to) in [(60, 10.0, 10.5), (64, 10.5, 11.0), (67, 11.0, 12.6)] {
        app.record_live(vec![(channels[4], taken(key, true, from)), (channels[4], taken(key, false, to))]);
    }
    assert_eq!(app.project().patterns.len(), count);
    let _ = app.update(Message::WritePlayed);
    let played = app.current_pattern();
    assert_eq!((app.project().patterns.len(), played.name.as_str(), played.steps), (count + 1, "Played", 32));
    let keys: Vec<_> = played.notes_of(channels[4]).iter().map(|n| (n.start, n.key)).collect();
    assert_eq!(keys, [(0, 60), (960, 64), (1920, 67)]);
    let _ = app.update(Message::Channel(channels[4]));
    let _ = app.update(Message::Dock(Dock::Notes));
    let picked = app.current_notes().into_iter().enumerate().map(|(i, n)| (n.0, i == 1)).collect();
    let _ = app.update(Message::Notes(NotesAct::Put(picked)));
    let _ = app.update(Message::Notes(NotesAct::Done));
    let _ = app.update(Message::Notes(NotesAct::Apply(NoteTool::Mute)));
    assert_eq!(app.current_pattern().played(channels[4]).len(), 2);
    shoot(&app, "58-muted-notes");
}

#[test]
fn drum_pads_are_shown_and_named_in_the_notes() {
    let mut app = app();
    let _ = app.update(Message::Instrument(None, DeviceChoice::Pads));
    let _ = app.update(Message::Pads(PadAct::Press(42)));
    shoot(&app, "59-pads");
    let _ = app.update(Message::Pads(PadAct::Release));
    let channel = app.channel.unwrap();
    let pattern = app.pattern;
    let notes = [36, 42, 46, 38].iter().enumerate().map(|(i, key)| Note::new(i as u32 * 480, 240, *key)).collect();
    app.edit("Notes", |p| p.set_notes(pattern, channel, notes));
    let _ = app.update(Message::OpenNotes(channel));
    shoot(&app, "60-pad-notes");
    let _ = app.update(Message::Pads(PadAct::Page(false)));
    let _ = app.update(Message::OpenChannel(channel));
    shoot(&app, "61-pad-wires");
}

#[test]
fn recording_can_replace_the_old_notes() {
    for replaces in [false, true] {
        let mut app = app();
        demo(&mut app);
        (app.settings.begins, app.settings.replaces) = (Begins::Now, replaces);
        let _ = app.update(Message::SongMode(false));
        let _ = app.update(Message::Stop);
        let channel = app.project().channels[4].id;
        let _ = app.update(Message::Channel(channel));
        let before = app.current_pattern().notes_of(channel).len();
        let _ = app.update(Message::Record);
        let _ = app.update(Message::Play);
        tick(&mut app, 12);
        let taken = |on, tick: f64| Taken { channel: 0, recording: true, key: 90, velocity: 0.7, on, tick, seconds: tick / 1920.0, running: true };
        app.record_live(vec![(channel, taken(true, 240.0)), (channel, taken(false, 480.0))]);
        tick(&mut app, 30);
        let _ = app.update(Message::Play);
        let notes = app.current_pattern().notes_of(channel).to_vec();
        assert!(notes.iter().any(|n| n.key == 90), "{notes:?}");
        let old = notes.iter().filter(|n| n.key != 90).count();
        assert!(if replaces { old > 0 && old < before && notes.iter().all(|n| n.key == 90 || n.start > 0) } else { old == before }, "{old} of {before}");
    }
}

#[test]
fn something_can_be_dropped_into_another_window() {
    let mut app = app();
    demo(&mut app);
    let _ = app.open_windows();
    let _ = app.update(Message::Dock(Dock::Mixer));
    let _ = app.update(Message::Detach(Dock::Mixer));
    let page = app.windows.pages[0];
    let _ = app.update(Message::Tick);
    let effect = Load::Device(DeviceChoice::BuiltIn("flanger"), false);
    let count = |app: &App| app.project().tracks.iter().flat_map(|t| &t.slots).count();
    let before = count(&app);
    let over = |app: &App| {
        let mut ui = drawn(app.windows.pages[0].size, app.window_view(page.id));
        let at = ui.find("Kick").unwrap().bounds().center();
        ui.point_at(at);
        ui.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(std::time::Instant::now()))]);
        ui.into_messages().collect::<Vec<_>>()
    };
    let _ = app.update(Message::Drag(DragAct::Start(effect.clone(), "Flanger".into())));
    assert!(over(&app).is_empty(), "nothing happens before the button is let go");
    let _ = app.update(Message::Drag(DragAct::End { outside: false }));
    assert!(over(&app).is_empty(), "it was let go inside the first window");
    let _ = app.update(Message::Drag(DragAct::Start(effect, "Flanger".into())));
    let _ = app.update(Message::Drag(DragAct::End { outside: true }));
    for message in over(&app) {
        let _ = app.update(message);
    }
    assert_eq!(count(&app), before + 1);
    assert!(over(&app).is_empty(), "it is dropped once");
}

#[test]
fn things_in_the_browser_have_tags() {
    let mut app = app();
    let _ = app.update(Message::Browser(BrowserAct::Tab(Tab::Instruments)));
    let _ = app.update(Message::OpenPopup(Popup::Tags("device:synth".into(), "Synth".into()), Point::new(60.0, 200.0)));
    let _ = app.update(Message::Rename(Naming::Tag("device:synth".into())));
    let _ = app.update(Message::Text("Bass ".into()));
    let _ = app.update(Message::Submit);
    let _ = app.update(Message::Browser(BrowserAct::Tag("device:fm".into(), "bass".into())));
    let _ = app.update(Message::Browser(BrowserAct::Tag("device:pluck".into(), "strings".into())));
    let shown = |app: &App, text: &str| drawn(app.size, app.view()).find(text).is_ok();
    assert!(shown(&app, "bass") && shown(&app, "strings") && shown(&app, "Drum Pads"));
    let _ = app.update(Message::Browser(BrowserAct::ShowTag(Some("bass".into()))));
    assert!(!shown(&app, "Drum Pads"));
    let _ = app.update(Message::OpenPopup(Popup::Tags("device:synth".into(), "Synth".into()), Point::new(120.0, 150.0)));
    shoot(&app, "80-tags");
    let _ = app.update(Message::ClosePopup);
    let _ = app.update(Message::Browser(BrowserAct::Tab(Tab::Samples)));
    assert!(!shown(&app, "bass"), "samples have their own tags");
}

#[test]
fn new_menus_and_the_formula_are_shown() {
    let mut app = app();
    demo(&mut app);
    let _ = app.update(Message::Dock(Dock::Notes));
    app.show_notes();
    let _ = app.update(Message::Notes(NotesAct::Tool(zestloops::message::Tool::Select)));
    let pick = |app: &mut App| {
        let first: Vec<_> = app.current_notes().iter().take(3).map(|n| (n.0.start, n.0.key)).collect();
        app.notes.selected = first.into_iter().collect();
    };
    pick(&mut app);
    let _ = app.update(Message::OpenPopup(Popup::NoteProperty(false), Point::new(500.0, 420.0)));
    shoot(&app, "81-note-property");
    let _ = app.update(Message::OpenPopup(Popup::Progressions, Point::new(600.0, 200.0)));
    shoot(&app, "82-progressions");
    let _ = app.update(Message::ClosePopup);
    let id = app.project().automations[0].id;
    let _ = app.update(Message::Formula(id));
    let _ = app.update(Message::Text("sine(beat) * x".into()));
    shoot(&app, "83-formula");
    let _ = app.update(Message::Submit);
    assert!(app.project().automations[0].points.len() > 10 && app.dialog.is_none());
    let _ = app.update(Message::Formula(id));
    let _ = app.update(Message::Text("sine(".into()));
    shoot(&app, "84-formula-mistake");
    let _ = app.update(Message::CloseDialog);
    let synth = app.project().channels[4].id;
    let _ = app.update(Message::OpenChannel(synth));
    let _ = app.update(Message::PlayingPage(true));
    shoot(&app, "85-player");
    let _ = app.update(Message::Settings(zestloops::message::SettingsAct::ControllerScript("Step grid".into())));
    let _ = app.update(Message::ShowMidi);
    shoot(&app, "86-controller");
    let _ = app.update(Message::CloseDialog);
    let track = app.project().channels[4].track;
    app.add_effect(track, &DeviceChoice::BuiltIn("insert"));
    shoot(&app, "87-insert");
    let slot = app.slot.unwrap();
    app.set_round_trip(slot, Some(612));
    assert_eq!(app.shown(&zestloops_model::ParamTarget { owner: zestloops_model::ParamOwner::Slot(slot), param: "delay".into() }).unwrap().value, 612.0);
    app.set_round_trip(slot, None);
    let _ = app.update(Message::ShowExport);
    shoot(&app, "88-export-with-insert");
    let _ = app.update(Message::CloseDialog);
    app.bay_running = true;
    app.sessions_known(Some("Default".into()), vec!["Default".into(), "Studio".into()]);
    let _ = app.update(Message::BaySession(Some("Studio".into())));
    let _ = app.update(Message::OpenPopup(Popup::ZestBay, Point::new(1200.0, 880.0)));
    shoot(&app, "89-zestbay");
    let _ = app.update(Message::ClosePopup);
    app.dialog = Some(zestloops::dialogs::Dialog::BaySession("Studio".into()));
    shoot(&app, "90-session");
}

#[test]
fn patterns_are_named_and_the_rack_tells_song_from_channel() {
    let mut app = app();
    demo(&mut app);
    let _ = app.update(Message::Dock(Dock::Rack));
    let _ = app.update(Message::Resized(iced::window::Id::unique(), Size::new(1060.0, 900.0)));
    let (kick, synth) = (app.project().channels[0].id, app.project().channels[4].id);
    let _ = app.update(Message::Channel(synth));
    shoot(&app, "91-rack-written");
    let _ = app.update(Message::Channel(kick));
    let _ = app.update(Message::RackGraph(Some(zestloops_model::note_tools::Property::Velocity)));
    shoot(&app, "92-rack-steps");
    let _ = app.update(Message::OpenPopup(Popup::Pattern, Point::new(700.0, 90.0)));
    shoot(&app, "93-pattern-menu");
    let _ = app.update(Message::ClosePopup);
    let _ = app.update(Message::NamePattern);
    let _ = app.update(Message::ShowPattern);
    shoot(&app, "94-new-pattern");
    let _ = app.update(Message::CloseDialog);
    let second = app.pattern;
    let _ = app.update(Message::Channel(synth));
    let _ = app.update(Message::NumberedPattern(1));
    for (text, wanted) in [("Open notes", vec![Message::OpenNotes(synth)]), ("New pattern", vec![Message::NamePattern])] {
        let mut ui = drawn(app.size, app.view());
        ui.click(text).unwrap();
        assert_eq!(format!("{:?}", ui.into_messages().collect::<Vec<_>>()), format!("{wanted:?}"));
    }
    let _ = app.update(Message::Pattern(second));
    let row = middle_of(&app, "Pattern 1");
    let list = Point::new(130.0, 60.0);
    for at in [list, row] {
        let mut ui = drawn(app.size, app.view());
        ui.point_at(at);
        let _ = ui.simulate([iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))]);
        let messages: Vec<_> = ui.into_messages().collect();
        assert!(matches!(messages[..], [Message::PatternMenu(id, _)] if id == second || at == row), "{messages:?}");
    }
}

#[test]
fn effects_are_reached_from_the_channel_and_the_pattern() {
    let mut app = app();
    demo(&mut app);
    let (kick, synth) = (app.project().channels[0].id, app.project().channels[4].id);
    let (master, first) = (app.project().master().id, app.pattern);
    let _ = app.update(Message::RouteChannel(kick, master));
    let _ = app.update(Message::ChannelEffect(kick, DeviceChoice::BuiltIn("flanger")));
    let own = app.project().channel(kick).unwrap().track;
    let slot = app.project().track(own).unwrap().slots[0].id;
    assert!(own != master && app.slot == Some(slot) && app.dock == Dock::Device && app.channel == Some(kick));
    let _ = app.update(Message::LimitSlot(slot, first));
    let _ = app.update(Message::PatternEffect(first, DeviceChoice::BuiltIn("reverb")));
    let whole = app.project().master().slots.last().unwrap().clone();
    assert_eq!((whole.only_in, app.project().effects_only_in(first).count()), (vec![first], 2));
    let _ = app.update(Message::OpenSlot(slot));
    shoot(&app, "31-effect-of-a-channel");
    let _ = app.update(Message::Dock(Dock::Rack));
    shoot(&app, "32-effects-in-the-rack");
    let on_kick = middle_of(&app, "Flanger");
    let mut ui = drawn(app.size, app.view());
    ui.point_at(on_kick);
    ui.simulate(iced_test::simulator::click());
    let sent: Vec<Message> = ui.into_messages().collect();
    assert!(matches!(sent.as_slice(), [Message::OpenSlot(id)] if *id == slot), "{sent:?}");
    let _ = app.update(Message::Browser(BrowserAct::AddEffect(DeviceChoice::BuiltIn("delay"))));
    assert_eq!(app.project().track(own).unwrap().slots.len(), 2);
    let _ = app.update(Message::OpenPopup(Popup::Slot(slot), Point::new(500.0, 500.0)));
    shoot(&app, "33-effect-menu");
    let _ = app.update(Message::ClosePopup);
    let _ = app.update(Message::Channel(synth));
    let _ = app.update(Message::Dock(Dock::Notes));
    shoot(&app, "34-effects-beside-the-notes");
    assert!(app.effects_beside_notes());
    let _ = app.update(Message::Notes(NotesAct::Effects));
    assert!(!app.effects_beside_notes());
    let _ = app.update(Message::FreeSlot(slot));
    assert!(app.project().slot(slot).unwrap().only_in.is_empty());
}

#[test]
fn a_selected_clip_at_the_start_has_its_whole_outline() {
    let mut app = app();
    demo(&mut app);
    let clip = app.project().clips[0].id;
    let _ = app.update(Message::Song(SongAct::Select(vec![clip])));
    app.song.scale *= 2.0;
    shoot(&app, "35-selected-clip");
    let _ = app.update(Message::Song(SongAct::ScrollTo(3840.0 * 3.0)));
    let _ = app.update(Message::PatternSteps(128));
    let _ = app.update(Message::Dock(Dock::Rack));
    let _ = app.update(Message::RackScroll(700.0));
    shoot(&app, "36-scrolled-sideways");
}

#[test]
fn the_rack_is_scrolled_with_the_wheel_and_its_bar() {
    let mut app = app();
    let _ = app.update(Message::PatternSteps(128));
    let _ = app.update(Message::Dock(Dock::Rack));
    let hat = middle_of(&app, "Hat");
    let act = |app: &mut App, at: Point, events: Vec<iced::Event>| {
        let mut ui = drawn(app.size, app.view());
        ui.point_at(at);
        ui.simulate(events);
        let sent: Vec<Message> = ui.into_messages().collect();
        sent.into_iter().for_each(|m| _ = app.update(m));
    };
    let wheel = |x: f32| iced::Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Lines { x, y: 0.0 } });
    let on_steps = Point::new(hat.x + 400.0, hat.y);
    act(&mut app, on_steps, vec![wheel(-4.0)]);
    assert_eq!(app.rack_from, 240.0);
    let pattern = app.pattern;
    let channel = app.project().channels[3].id;
    act(&mut app, on_steps, iced_test::simulator::click().collect());
    let shifted = app.project().pattern(pattern).unwrap().notes_of(channel)[0].step_index();
    let _ = app.update(Message::RackScroll(0.0));
    act(&mut app, on_steps, iced_test::simulator::click().collect());
    let notes = app.project().pattern(pattern).unwrap().notes_of(channel).to_vec();
    assert_eq!((notes.len(), notes[0].step_index() + 10), (2, shifted));
}

#[test]
fn an_effect_is_dropped_on_a_channel() {
    let mut app = app();
    let _ = app.update(Message::Dock(Dock::Rack));
    let _ = app.update(Message::Browser(BrowserAct::Tab(Tab::Effects)));
    let _ = app.update(Message::Browser(BrowserAct::Search("flang".into())));
    let snare = app.project().channels[1].clone();
    let on_snare = middle_of(&app, &snare.name);
    drag(&mut app, "Flanger", on_snare);
    let track = app.project().channel(snare.id).unwrap().track;
    assert_eq!((app.project().track(track).unwrap().slots.len(), app.channel), (1, Some(snare.id)));
}
