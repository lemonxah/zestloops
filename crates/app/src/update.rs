use std::time::{Duration, Instant};

use iced::Task;
use zest_host_ipc::ScanMessage;
use zestloops_engine::PluginOwner;
use zestloops_engine::engine::{Message as Command, WORTH_SHARING};
use zestloops_engine::plugins::plugin_mut;
use zestloops_link::{BayCommand, BayEvent};
use zestloops_model::{ClipSource, Project};

use crate::app::{App, Focus, MeterKey};
use crate::automate::Goal;
use crate::dialogs::Dialog;
use crate::files::{blocking, pick_folder};
use crate::message::{After, BrowserAct, Dock, Message, MotionAct, Naming, Popup, SettingsAct};
use crate::settings;
use crate::theme;

const RETRY: Duration = Duration::from_secs(3);
const DESKTOP_WAIT: Duration = Duration::from_secs(1);
const RECONNECT: Duration = Duration::from_secs(2);
const FALL: f32 = 0.86;

impl App {
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let message = match message {
            Message::InWindow(id, message) => {
                self.windows.current = Some(id);
                *message
            }
            message => message,
        };
        let closes = self.popup.is_some()
            && !matches!(
                message,
                Message::Tick
                    | Message::Nothing
                    | Message::DesktopMode(_)
                    | Message::Key(_)
                    | Message::Resized(..)
                    | Message::PluginSearch(_)
                    | Message::OpenPopup(..)
                    | Message::ParamMenu(..)
                    | Message::SampleLoaded(_)
                    | Message::PreviewLoaded(_)
                    | Message::Bounced(..)
                    | Message::FoundTempo(..)
                    | Message::RenderedTrack(..)
                    | Message::Stretched(..)
            );
        if closes {
            self.popup = None;
        }
        match message {
            Message::Nothing => {}
            Message::Tick => return self.on_tick(),
            Message::Key(event) => return self.key(event),
            Message::Resized(id, size) => self.resized(id, size),
            Message::InWindow(..) => {}
            Message::Dropped(path) => return self.dropped(path),
            Message::CloseRequested(id) => return self.close_window(id),
            Message::Param(target, value) => self.set_param(target, value, false),
            Message::ParamOnce(target, value) => self.set_param(target, value, true),
            Message::ParamDone => self.finish_motions(),
            Message::Learn(target) => self.learn(target),
            Message::Unlink(target) => self.unlink(&target),
            Message::Tap => self.tap(),
            Message::WriteSlices(channel) => self.write_slices(channel),
            Message::Bounce(clip) => return self.bounce(clip),
            Message::Bounced(clip, result) => return self.bounced(clip, result),
            Message::RenderTrack(id, freeze) => return self.render_track(id, freeze),
            Message::RenderedTrack(id, freeze, result) => return self.rendered_track(id, freeze, result),
            Message::Unfreeze(id) => self.edit("Unfreeze", |p| p.freeze(id, None)),
            Message::TrackIn(id) => {
                self.edit("Track input", |p| p.track_mut(id).map(|t| (t.takes_in, t.armed) = (!t.takes_in, false)));
            }
            Message::ArmTrack(id) => {
                self.edit("Arm track", |p| p.track_mut(id).map(|t| (t.armed, t.takes_in) = (!t.armed, true)));
                if self.project().track(id).is_some_and(|t| t.armed) && !self.record_audio {
                    self.record_audio = true;
                    self.connect_sound();
                }
            }
            Message::HearInput(id) => {
                self.edit("Track input", |p| p.track_mut(id).map(|t| t.quiet_in = !t.quiet_in));
            }
            Message::TrackSource(id, source) => {
                self.edit("Track input", |p| p.track_mut(id).map(|t| (t.source, t.takes_in) = (source, true)));
            }
            Message::InsertEnd(id, is_send, end) => {
                self.edit("Connect the insert", |p| {
                    p.slot_mut(id).map(|s| if is_send { s.goes_to = end } else { s.comes_from = end })
                });
                self.connect_sound();
            }
            Message::MeasureInsert(id) => self.controller.measure(id),
            Message::TrackOut(id) => {
                self.edit("Track output", |p| p.track_mut(id).map(|t| t.gives_out = !t.gives_out));
            }
            Message::CutGroup(id, group) => {
                self.edit("Change cut group", |p| p.channel_mut(id).map(|c| c.cut = group));
            }
            Message::SetOut(id, number, track) => {
                self.edit("Route an output", |p| p.set_out(id, number, track));
            }
            Message::SeparateOuts(id, count) => {
                self.edit("Separate the outputs", |p| p.separate_outs(id, count));
            }
            Message::MonoOuts(id) => {
                self.edit("Outputs one by one", |p| p.channel_mut(id).map(|c| c.mono_outs = !c.mono_outs));
            }
            Message::PlayAlso(id, other) => {
                self.edit("Link channels", |p| {
                    let Some(channel) = p.channel_mut(id) else { return };
                    let before = channel.also.len();
                    channel.also.retain(|c| *c != other);
                    if channel.also.len() == before {
                        channel.also.push(other);
                    }
                });
            }
            Message::Spread(id, hits) => {
                let pattern = self.pattern;
                self.edit("Spread steps", |p| p.euclid(pattern, id, hits));
            }
            Message::RandomSteps(id, amount) => {
                let (pattern, seed) = (self.pattern, self.seed());
                self.edit("Random steps", |p| p.random_steps(pattern, id, amount, seed));
            }
            Message::RandomLevels(id) => self.random_levels(id),
            Message::Group(id, group) => {
                self.edit("Change group", |p| p.channel_mut(id).map(|c| c.group = group));
            }
            Message::ShowGroup(group) => self.rack_group = group,
            Message::Motion(act) => {
                let is_last = matches!(act, MotionAct::Add(_) | MotionAct::Put(Goal::Modulator, _));
                self.motion_act(act);
                if is_last {
                    return iced::widget::operation::snap_to_end(crate::motion_view::MOTION_LIST);
                }
            }
            Message::Launch(act) => return self.launch_act(act),
            Message::Editor(act) => return self.editor_act(act),
            Message::RestartLoudness => self.analyser.restart(),
            Message::HistoryTo(steps) => {
                for _ in 0..steps.unsigned_abs() {
                    if steps < 0 { self.history.undo() } else { self.history.redo() };
                }
                return self.after_undo();
            }
            Message::NewFrom(path) => return self.unless_unsaved(After::From(path)),
            Message::OpenVersion(path) => return self.unless_unsaved(After::From(path)),
            Message::OpenedCopy(path, result) => return self.opened_copy(path, result),
            Message::RemoveTemplate(path) => match std::fs::remove_file(&path) {
                Ok(()) => self.toast("Deleted the template"),
                Err(e) => self.error(format!("The template could not be deleted: {e}")),
            },
            Message::TrackPreset(id, name) => self.load_track_preset(id, &name),
            Message::RemoveTrackPreset(name) => self.remove_track_preset(&name),
            Message::CloneTrack(id) => {
                if let Some(new) = self.edit("Duplicate mixer track", |p| p.clone_track(id)) {
                    self.track = new;
                }
            }
            Message::ChooseKeys(id) => self.choosing_keys = id,
            Message::ResetKeys(id) => {
                self.settings.keys.remove(id);
                self.settings_changed();
            }
            Message::ShowMidi => {
                self.dialog = Some(Dialog::Midi);
                self.controller_names = self.device.controllers();
            }
            Message::LearnGlobal(id) => self.learning = id.map(crate::app::Learning::Global),
            Message::UnlinkGlobal(id) => {
                self.settings.links.retain(|l| l.to != id);
                self.settings_changed();
            }
            Message::PlayingPage(on) => self.playing_page = on,
            Message::SendBefore(from, to) => {
                self.edit("Change route", |p| {
                    let send = p.track_mut(from).and_then(|t| t.sends.iter_mut().find(|s| s.to == to));
                    send.map(|s| s.before = !s.before)
                });
            }
            Message::Stretched(key, sample) => self.stretched(key, sample),
            Message::ParamMenu(target, at) => {
                self.hint = Some(target.clone());
                self.open_popup(Popup::Param(target), at);
            }
            Message::Hint(target) => self.hint = Some(target),
            Message::TypeValue(target) => return self.type_value(target),
            Message::Automate(target) => self.automate(target, None),
            Message::OpenPopup(popup, at) => self.open_popup(popup, at),
            Message::ClosePopup => {}
            Message::CloseDialog => {
                if matches!(self.dialog, Some(Dialog::Settings)) {
                    self.settings_changed();
                }
                self.close_dialog();
            }
            Message::Formula(id) => return self.open_formula(id),
            Message::Text(new) => {
                if let Some(Dialog::Formula(draft)) = &self.dialog {
                    self.write_formula(draft.id, new);
                    return Task::none();
                }
                if let Some(Dialog::Rename { text, .. } | Dialog::Value { text, .. }) = &mut self.dialog {
                    *text = new;
                }
            }
            Message::Submit => self.submit(),
            Message::DockHeight(height) => {
                self.dock_height = height.clamp(160.0, (self.size.height / self.settings.scale - 260.0).max(160.0));
            }
            Message::Dock(page) => return self.choose_page(page),
            Message::Detach(page) => return self.detach(page),
            Message::ToggleBrowser => self.browser_open = !self.browser_open,
            Message::Play => return self.toggle_play(),
            Message::Stop => {
                if self.is_playing() {
                    return self.stop();
                }
                self.play_from = 0.0;
                self.controller.send(Command::Seek(0.0));
                self.controller.send(Command::Panic);
            }
            Message::Record => {
                self.record = !self.record;
                if !self.record && self.is_waiting() {
                    return self.stop();
                }
                self.follow_recording();
                self.send_recording();
            }
            Message::RecordAudio => {
                self.record_audio = !self.record_audio;
                self.connect_sound();
            }
            Message::Metronome => {
                self.settings.metronome = !self.settings.metronome;
                self.settings_changed();
                self.controller.send(Command::Metronome(self.settings.metronome));
            }
            Message::SongMode(on) => self.set_song_mode(on),
            Message::Meter(meter) => {
                self.edit("Change time signature", |p| p.meter = meter);
                self.send_tempo();
            }
            Message::Undo | Message::Redo => {
                let undo = matches!(message, Message::Undo);
                let label = if undo { self.history.undo() } else { self.history.redo() };
                if let Some(label) = label {
                    self.toast(format!("{} {}", if undo { "Undid" } else { "Redid" }, label.to_lowercase()));
                    return self.after_undo();
                }
            }
            Message::New => return self.unless_unsaved(After::New),
            Message::Open => return self.choose_project(),
            Message::OpenPath(path) => return self.open_any(path),
            Message::OpenAutosave => return self.unless_unsaved(After::Open(settings::autosave_path())),
            Message::Save => return self.save(),
            Message::SaveAs => return self.save_as(),
            Message::SaveTo(Some(path)) => return self.save_to(path),
            Message::SaveTo(None) => self.after_save = None,
            Message::Saved(path, result) => return self.saved(path, result),
            Message::Opened(path, result) => return self.opened(path, result),
            Message::Discard(after) => return self.go_on(after),
            Message::SaveThen(after) => {
                self.dialog = None;
                self.after_save = Some(after);
                return self.save();
            }
            Message::ShowExport => self.show_export(),
            Message::ShowSettings => {
                self.dialog = Some(Dialog::Settings);
                self.connect_sound();
            }
            Message::ShowKeys => self.dialog = Some(Dialog::Keys),
            Message::Export(act) => return self.export_act(act),
            Message::Exported(result) => self.exported(result),
            Message::ImportMidi => return self.pick_midi(),
            Message::ImportMidiFile(path) => self.import_midi(&path),
            Message::ExportMidi => return self.pick_midi_export(),
            Message::DesktopMode(mode) => {
                theme::set_dark(mode != iced::theme::Mode::Light);
                theme::choose(&self.settings.palette);
            }
            Message::Script(act) => return self.script_act(act),
            Message::Patch(act) => self.patch_act(act),
            Message::ExportSong => return self.pick_song_export(),
            Message::ExportSongTo(path) => return path.map_or(Task::none(), |path| self.export_song(path)),
            Message::SongExported(Ok(text)) => self.toast(text),
            Message::SongExported(Err(text)) => self.error(text),
            Message::SongImported(path, result) => return self.song_imported(path, result),
            Message::ExportMidiTo(path) => {
                if let Some(path) = path {
                    self.export_midi(&path);
                }
            }
            Message::SampleLoaded(result) => self.sample_loaded(result),
            Message::PreviewLoaded(Ok(sample)) => self.controller.send(Command::Preview(Some(sample))),
            Message::PreviewLoaded(Err(message)) => self.error(message),
            Message::Settings(act) => return self.settings_act(act),
            Message::FolderPicked(folder, is_plugins) => self.folder_picked(folder, is_plugins),
            Message::Rename(what) => return self.start_rename(what),
            Message::Colour(what, color) => self.recolour(what, color),
            Message::Notes(act) => self.notes_act(act),
            Message::Song(act) => return self.song_act(act),
            Message::Browser(act) => return self.browser_act(act),
            Message::ShowZestBay => self.tell_bay(BayCommand::ShowWindow),
            Message::BaySession(name) => self.edit("Choose a ZestBay session", |p| p.bay_session = name),
            Message::SwitchBay(name) => {
                self.dialog = None;
                self.tell_bay(BayCommand::SwitchSession(name));
            }
            Message::MoveToBay(track) => self.move_to_bay(track),
            other => return self.project_act(other),
        }
        Task::none()
    }

    fn project_act(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Pattern(id) => self.choose_pattern(id),
            Message::NextPattern(by) => {
                let patterns = &self.project().patterns;
                let at = patterns.iter().position(|p| p.id == self.pattern).unwrap_or(0) as i32;
                let next = (at + by).rem_euclid(patterns.len() as i32) as usize;
                let id = patterns[next].id;
                self.choose_pattern(id);
            }
            Message::AddPattern => self.next_unused_pattern(),
            Message::NamePattern => {
                self.next_unused_pattern();
                return self.start_rename(Naming::Pattern(self.pattern));
            }
            Message::FirstPattern => match self.project().first_unused_pattern() {
                Some(id) => self.choose_pattern(id),
                None => self.next_unused_pattern(),
            },
            Message::NumberedPattern(number) => {
                if let Some(id) = self.project().patterns.get(number.saturating_sub(1)).map(|p| p.id) {
                    self.choose_pattern(id);
                }
            }
            Message::InsertPattern(before) => {
                let id = self.edit("Insert pattern", |p| p.insert_pattern(before));
                self.choose_pattern(id);
            }
            Message::MovePattern(id, by) => self.edit("Move pattern", |p| p.move_pattern(id, by)),
            Message::SplitPattern(id) => {
                let made = self.edit("Split pattern", |p| p.split_pattern(id));
                match made.first() {
                    Some(first) => {
                        self.choose_pattern(*first);
                        self.toast(format!("Made {} patterns", made.len()));
                    }
                    None => self.toast("Only one channel plays in this pattern"),
                }
            }
            Message::SelectPattern(id) => {
                let clips = self.project().clips.iter().filter(|c| c.source == ClipSource::Pattern(id));
                self.song.selected = clips.map(|c| c.id).collect();
                self.focus = Focus::Song;
                if self.song.selected.is_empty() {
                    self.toast("This pattern is not in the song");
                }
            }
            Message::ShowPattern => {
                self.browser_open = true;
                self.browser.tab = crate::browser::Tab::Project;
                self.browser.search.clear();
            }
            Message::PatternMenu(id, at) => {
                self.choose_pattern(id);
                self.open_popup(Popup::Pattern, at);
            }
            Message::ClonePattern(id) => {
                if let Some(id) = self.edit("Copy pattern", |p| p.clone_pattern(id)) {
                    self.choose_pattern(id);
                }
            }
            Message::RemovePattern(id) => {
                self.edit("Remove pattern", |p| p.remove_pattern(id));
                let pattern = self.pattern;
                self.choose_pattern(pattern);
            }
            Message::PatternSteps(steps) => {
                let pattern = self.pattern;
                self.edit("Change pattern length", |p| p.set_steps(pattern, steps));
            }
            Message::Channel(id) => self.select_channel(id),
            Message::OpenChannel(id) => {
                self.select_channel(id);
                self.show_page(Dock::Device);
            }
            Message::OpenNotes(id) => {
                self.select_channel(id);
                self.show_page(Dock::Notes);
                self.focus = Focus::Notes;
                self.show_notes();
            }
            Message::Step(channel, step, on) => {
                let pattern = self.pattern;
                self.drag_edit("steps", "Change steps", |p| p.toggle_step(pattern, channel, step, on));
            }
            Message::StepRange(channel, from, to, on) => {
                let pattern = self.pattern;
                self.drag_edit("steps", "Change steps", |p| {
                    for step in from.min(to)..=from.max(to) {
                        p.toggle_step(pattern, channel, step, on);
                    }
                });
            }
            Message::StepsDone => self.history.end_gesture(),
            Message::StepValue(channel, step, value) => self.set_step_value(channel, step, value),
            Message::RackGraph(property) => self.rack_graph = property,
            Message::Preset(owner, choice) => return self.load_preset(owner, &choice),
            Message::Program(id, program) => {
                self.programs.insert(id, program);
                self.controller.choose_program(id, program);
            }
            Message::NewBand => return self.unless_unsaved(After::Band),
            Message::RemovePreset(owner, name) => self.remove_preset(owner, &name),
            Message::ShowTrack(id) => {
                self.track = id;
                self.show_page(Dock::Mixer);
            }
            Message::SeekPattern(tick) => self.seek_pattern(tick),
            Message::MuteChannel(id) => {
                self.edit("Mute", |p| p.channel_mut(id).map(|c| c.mute = !c.mute));
            }
            Message::SoloChannel(id) => {
                self.edit("Solo", |p| p.channel_mut(id).map(|c| c.solo = !c.solo));
            }
            Message::RouteChannel(id, track) => {
                self.edit("Change mixer track", |p| p.channel_mut(id).map(|c| c.track = track));
            }
            Message::RouteClip(id, to) => {
                self.edit("Change mixer track", |p| {
                    if let Some(ClipSource::Audio { track, .. }) = p.clip_mut(id).map(|c| &mut c.source) {
                        *track = to;
                    }
                });
                self.brush_like(id);
            }
            Message::Separate(id) => return self.separate(id),
            Message::Separated(id, done) => return self.separated(id, done),
            Message::RouteToNewTrack(id) => {
                self.edit("Change mixer track", |p| {
                    let name = p.channel(id).map(|c| c.name.clone()).unwrap_or_default();
                    let track = p.add_track(&name);
                    p.channel_mut(id).map(|c| c.track = track)
                });
            }
            Message::CloneChannel(id) => {
                self.capture_plugin(PluginOwner::Channel(id));
                if let Some(id) = self.edit("Copy channel", |p| p.clone_channel(id)) {
                    self.select_channel(id);
                }
            }
            Message::RemoveChannel(id) => self.remove_channel(id),
            Message::MoveChannel(id, by) => {
                let at = self.project().channels.iter().position(|c| c.id == id).unwrap_or(0) as i32;
                self.edit("Move channel", |p| p.move_channel(id, (at + by).max(0) as usize));
            }
            Message::FillSteps(id, every) => self.fill_steps(id, every),
            Message::ClearSteps(id) => {
                let pattern = self.pattern;
                self.edit("Clear notes", |p| p.set_notes(pattern, id, Vec::new()));
            }
            Message::WritePlayed => self.write_played(),
            Message::Drag(act) => return self.drag_act(act),
            Message::Pads(act) => return self.pad_act(act),
            Message::FindTempo(id, fit) => return self.find_tempo(id, fit),
            Message::FoundTempo(id, fit, tempo) => self.found_tempo(id, fit, tempo),
            Message::RepeatSteps(id, steps) => {
                let pattern = self.pattern;
                self.edit("Repeat length", |p| p.set_repeat(pattern, id, steps));
            }
            Message::ShiftSteps(id, by) => self.shift_steps(id, by),
            Message::PlayChannel(id, on) => {
                if on {
                    self.controller.note_on(id, zestloops_model::DEFAULT_KEY, 0.8);
                } else {
                    self.controller.note_off(id, zestloops_model::DEFAULT_KEY);
                }
            }
            Message::Instrument(replaced, choice) => self.set_instrument(replaced, &choice),
            Message::Track(id) => self.track = id,
            Message::AddTrack => {
                let count = self.project().tracks.len();
                self.track = self.edit("Add mixer track", |p| p.add_track(&format!("Track {count}")));
            }
            Message::RemoveTrack(id) => self.edit("Remove mixer track", |p| p.remove_track(id)),
            Message::MuteTrack(id) => {
                self.edit("Mute", |p| p.track_mut(id).map(|t| t.mute = !t.mute));
            }
            Message::SoloTrack(id) => {
                self.edit("Solo", |p| p.track_mut(id).map(|t| t.solo = !t.solo));
            }
            Message::InvertTrack(id) => {
                self.edit("Flip polarity", |p| p.track_mut(id).map(|t| t.invert = !t.invert));
            }
            Message::ToggleSend(from, to) => {
                let has = self.project().track(from).is_some_and(|t| t.sends.iter().any(|s| s.to == to));
                if !self.edit("Change route", |p| p.set_send(from, to, (!has).then_some(1.0))) {
                    self.error("This route would send the sound in a circle");
                }
            }
            Message::Effect(track, choice) => self.add_effect(track, &choice),
            Message::ChannelEffect(channel, choice) => self.add_channel_effect(channel, &choice),
            Message::PatternEffect(pattern, choice) => self.add_pattern_effect(pattern, &choice),
            Message::OpenSlot(id) => self.open_slot(id),
            Message::LimitSlot(id, pattern) => self.edit("Limit effect", |p| p.limit_effect(id, pattern)),
            Message::FreeSlot(id) => {
                self.edit("Limit effect", |p| p.slot_mut(id).map(|s| s.only_in.clear()));
            }
            Message::RackScroll(from) => self.rack_from = from,
            Message::ToggleSlot(id) => {
                self.edit("Switch effect", |p| p.slot_mut(id).map(|s| s.enabled = !s.enabled));
            }
            Message::MoveSlot(id, by) => self.edit("Move effect", |p| p.move_effect(id, by)),
            Message::RemoveSlot(id) => self.remove_slot(id),
            Message::Sidechain(slot, from) => {
                if !self.edit("Change key input", |p| p.set_sidechain(slot, from)) {
                    self.error("This key input would send the sound in a circle");
                }
            }
            Message::PluginWindow(owner) => {
                let open = self.controller.plugins.get(owner).is_some_and(|p| p.window_open);
                if open {
                    self.controller.plugins.close_window(owner);
                } else {
                    let title = self.owner_title(owner);
                    self.controller.plugins.open_window(owner, &title);
                }
            }
            Message::RestartPlugin(owner) => {
                self.controller.plugins.restart(owner);
                self.sync();
            }
            Message::PluginTempo(owner, on) => self.edit("Tempo of a plugin", |p| {
                if let Some(plugin) = plugin_mut(p, owner) {
                    plugin.keeps_time = Some(on);
                }
            }),
            Message::PluginSearch(text) => self.plugin_search = text,
            Message::AddLane => {
                self.edit("Add song track", Project::add_lane);
            }
            Message::RemoveLane(id) => self.edit("Remove song track", |p| {
                if p.lanes.len() > 1 {
                    p.remove_lane(id);
                }
            }),
            Message::RemoveAutomation(id) => self.edit("Remove automation", |p| p.remove_automation(id)),
            _ => {}
        }
        Task::none()
    }

    pub fn owner_title(&self, owner: PluginOwner) -> String {
        match owner {
            PluginOwner::Channel(id) => self.project().channel(id).map(|c| c.name.clone()).unwrap_or_default(),
            PluginOwner::ChannelPart(..) | PluginOwner::SlotPart(..) => {
                let name = owner.device(self.project()).map(crate::params::device_name).unwrap_or_default();
                format!("{name} - {}", self.owner_title(owner.host()))
            }
            PluginOwner::Slot(id) => {
                let track = self.project().tracks.iter().find(|t| t.slots.iter().any(|s| s.id == id));
                let name = self.project().slot(id).map(|s| crate::params::device_name(&s.device)).unwrap_or_default();
                format!("{name} - {}", track.map_or("", |t| t.name.as_str()))
            }
        }
    }

    fn next_unused_pattern(&mut self) {
        let id = match self.project().unused_pattern_after(self.pattern) {
            Some(id) => id,
            None => self.edit("Add pattern", Project::add_pattern),
        };
        self.choose_pattern(id);
    }

    pub fn choose_pattern(&mut self, id: zestloops_model::PatternId) {
        self.pattern = id;
        self.notes.selected.clear();
        self.song.brush = ClipSource::Pattern(id);
        self.sync();
    }

    pub fn set_song_mode(&mut self, on: bool) {
        if self.song_mode == on {
            return;
        }
        self.song_mode = on;
        self.play_from = 0.0;
        self.controller.send(Command::Seek(0.0));
        self.sync();
    }

    fn seek_pattern(&mut self, tick: f64) {
        let tick = tick.min(self.current_pattern().length() as f64 - 1.0);
        let start = match self.song_mode {
            false => 0.0,
            true => {
                let source = ClipSource::Pattern(self.pattern);
                let Some(clip) = self.project().clips.iter().find(|c| c.source == source) else { return };
                clip.start as f64 - clip.offset as f64
            }
        };
        self.play_from = (start + tick).max(0.0);
        self.controller.send(Command::Seek(self.play_from));
        self.controller.shared.tick.store(self.play_from);
    }

    pub fn toggle_play(&mut self) -> Task<Message> {
        if self.is_playing() {
            return self.stop();
        }
        if self.record && self.record_audio {
            self.set_song_mode(true);
            self.start_audio_takes();
        }
        self.play_from = self.tick();
        self.controller.send(Command::Metronome(self.settings.metronome));
        self.send_recording();
        self.share_cores();
        self.controller.send(Command::Play(self.starts()));
        self.controller.shared.playing.store(true, std::sync::atomic::Ordering::Relaxed);
        self.follow_recording();
        Task::none()
    }

    fn share_cores(&mut self) {
        let load = if self.settings.one_core { f32::INFINITY } else { WORTH_SHARING };
        self.controller.send(Command::ShareAbove(load));
    }

    fn after_undo(&mut self) -> Task<Message> {
        self.notes.selected.clear();
        self.after_edit();
        self.send_tempo();
        self.load_samples(Default::default())
    }

    pub fn stop(&mut self) -> Task<Message> {
        self.finish_recording();
        self.finish_motions();
        self.controller.send(Command::Stop);
        self.finish_launches();
        self.controller.send(Command::Seek(self.play_from));
        self.controller.shared.playing.store(false, std::sync::atomic::Ordering::Relaxed);
        self.finish_audio_takes()
    }

    pub fn send_tempo(&self) {
        if let Some(bay) = self.bay.as_ref().filter(|_| self.settings.leads_zestbay && self.bay_running) {
            let project = self.project();
            bay.send(BayCommand::Tempo { bpm: project.bpm, beats: project.meter.beats, unit: project.meter.unit });
        }
    }

    fn settings_act(&mut self, act: SettingsAct) -> Task<Message> {
        match act {
            SettingsAct::Palette(name) => {
                theme::choose(&name);
                self.settings.palette = name;
            }
            SettingsAct::Output(route) => {
                self.settings.output = route;
                self.connect_sound();
            }
            SettingsAct::Input(route) => {
                self.settings.input = route;
                self.connect_sound();
            }
            SettingsAct::Keyboards(on) => {
                self.settings.hears_keyboards = on;
                self.connect_sound();
            }
            SettingsAct::Reconnect => self.restart_audio(),
            SettingsAct::Transport(on) => {
                self.settings.shares_transport = on;
                self.device.set_shares_transport(on);
            }
            SettingsAct::LeadZestBay(on) => {
                self.settings.leads_zestbay = on;
                self.send_tempo();
            }
            SettingsAct::Begins(begins) => self.settings.begins = begins,
            SettingsAct::AtEnd(end) => self.settings.at_end = end,
            SettingsAct::LinesUp(on) => self.settings.lines_up = on,
            SettingsAct::Replaces(on) => self.settings.replaces = on,
            SettingsAct::Punches(on) => self.settings.punches = on,
            SettingsAct::Cores(on) => {
                self.settings.one_core = !on;
                self.share_cores();
            }
            SettingsAct::TypeNotes(on) => self.settings.type_notes = on,
            SettingsAct::Scale(scale) => self.settings.scale = scale,
            SettingsAct::AddPluginFolder => {
                return Task::perform(pick_folder("Add a plugin folder"), |f| Message::FolderPicked(f, true));
            }
            SettingsAct::ControllerScript(name) => {
                self.settings.controller_script = name;
                self.load_surface();
                self.connect_sound();
            }
            SettingsAct::ControllerPort(port) => {
                self.settings.controller_port = port;
                self.connect_sound();
            }
            SettingsAct::RemovePluginFolder(path) => {
                self.settings.plugin_folders.retain(|p| *p != path);
                self.rescan();
            }
        }
        self.settings_changed();
        Task::none()
    }

    fn folder_picked(&mut self, folder: Option<std::path::PathBuf>, is_plugins: bool) {
        let Some(folder) = folder else { return };
        let list = if is_plugins { &mut self.settings.plugin_folders } else { &mut self.settings.sample_folders };
        if !list.contains(&folder) {
            list.push(folder);
        }
        self.settings_changed();
        if is_plugins {
            self.rescan();
        } else {
            self.browser.set_roots(&self.settings.sample_folders);
        }
    }

    fn browser_act(&mut self, act: BrowserAct) -> Task<Message> {
        match act {
            BrowserAct::Tab(tab) => {
                self.browser.tab = tab;
                self.browser.tag = None;
            }
            BrowserAct::Search(text) => self.browser.search = text,
            BrowserAct::Toggle(path) => self.browser.toggle(path),
            BrowserAct::ToggleGroup(name) => {
                if !self.browser.open_groups.remove(&name) {
                    self.browser.open_groups.insert(name);
                }
            }
            BrowserAct::Preview(path) => {
                self.browser.chosen = Some(path.clone());
                if zestloops_audio::sample_file::is_font(&path) {
                    return Task::none();
                }
                let bpm = self.settings.previews_in_tempo.then_some(self.project().bpm);
                let read = move || {
                    let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                    let sample = crate::samples::decode(&path, data).map_err(|e| format!("{}: {e}", path.display()))?;
                    Ok(std::sync::Arc::new(match bpm {
                        Some(bpm) => crate::takes::in_tempo(sample, bpm),
                        None => sample,
                    }))
                };
                return Task::perform(blocking(read), Message::PreviewLoaded);
            }
            BrowserAct::InTempo => {
                self.settings.previews_in_tempo = !self.settings.previews_in_tempo;
                self.settings_changed();
                if let Some(path) = self.browser.chosen.clone() {
                    return self.browser_act(BrowserAct::Preview(path));
                }
            }
            BrowserAct::StopPreview => self.controller.send(Command::Preview(None)),
            BrowserAct::AddSample(path) => return self.add_sample_channel(path),
            BrowserAct::ReplaceSample(path) => return self.replace_sample(path),
            BrowserAct::PlaceSample(path) => return self.place_sample(path, None, None),
            BrowserAct::Tag(key, tag) => {
                self.settings.toggle_tag(&key, &tag);
                self.settings_changed();
            }
            BrowserAct::ShowTag(tag) => self.browser.tag = tag,
            BrowserAct::Favourite(key) => {
                if !self.settings.favourites.remove(&key) {
                    self.settings.favourites.insert(key);
                }
                self.settings_changed();
            }
            BrowserAct::AddInstrument(choice) => self.set_instrument(None, &choice),
            BrowserAct::AddEffect(choice) => self.add_listed_effect(&choice),
            BrowserAct::AddFolder => {
                return Task::perform(pick_folder("Add a sample folder"), |f| Message::FolderPicked(f, false));
            }
            BrowserAct::RemoveFolder(path) => {
                self.settings.sample_folders.retain(|p| *p != path);
                self.browser.set_roots(&self.settings.sample_folders);
                self.settings_changed();
            }
            BrowserAct::Rescan => self.rescan(),
        }
        Task::none()
    }

    fn on_tick(&mut self) -> Task<Message> {
        let heard = self.controller.poll();
        self.plugin_notices(heard.plugins);
        let mut from_midi = self.midi_controls(heard.controls);
        if self.launches.pads {
            from_midi.extend(heard.pads.into_iter().filter_map(|key| self.press_pad(key)));
        }
        self.finish_moves();
        heard.round_trips.into_iter().for_each(|(slot, frames)| self.set_round_trip(slot, frames));
        self.follow_launches();
        let mut from_midi: Vec<_> = from_midi.into_iter().map(|message| self.update(message)).collect();
        from_midi.extend(self.follow_surface());
        self.follow_recording();
        self.watch_keyboards();
        if !heard.notes.is_empty() {
            self.record_live(heard.notes);
        }
        self.wind_tape();
        self.show_recorded();
        self.replace_passed();
        self.finish_still_motions();
        self.read_meters();
        self.listen_to_sound();
        self.follow_playhead();
        self.follow_automation();
        self.poll_scan();
        let commands = self.follow_commands();
        self.follow_desktop();
        self.read_audio_takes();
        let now = Instant::now();
        self.toasts.retain(|t| t.until > now);
        if !self.device.is_alive() && self.last_retry.elapsed() > RETRY {
            self.error("The sound server went away. Trying again.");
            self.restart_audio();
        } else if self.last_connect.elapsed() > RECONNECT {
            self.connect_sound();
        }
        Task::batch(from_midi.into_iter().chain(commands).chain([self.stretch_clips(), self.autosave()]))
    }

    fn follow_desktop(&mut self) {
        if self.settings.palette != theme::DESKTOP || self.desktop.0.elapsed() < DESKTOP_WAIT {
            return;
        }
        let changed = theme::desktop_changed();
        if changed.is_some() && changed != self.desktop.1 {
            theme::choose(theme::DESKTOP);
        }
        self.desktop = (Instant::now(), changed);
    }

    fn follow_automation(&mut self) {
        self.moving.clear();
        if !self.is_playing() {
            return;
        }
        if let Some(at) = self.pattern_tick() {
            for automation in self.current_pattern().moves.clone() {
                if !self.motions.list.iter().any(|m| m.target == automation.target) {
                    self.moving.insert(automation.target.clone(), automation.value_at(at));
                }
            }
        }
        if !self.song_mode {
            return;
        }
        let (tick, project) = (self.tick(), self.history.project());
        let heard = |lane| project.is_lane_heard(lane);
        let mut clips: Vec<_> = project.clips.iter().filter(|c| !c.mute && c.start as f64 <= tick && heard(c.lane)).collect();
        clips.sort_by_key(|c| c.start);
        for clip in clips {
            let ClipSource::Automation(id) = clip.source else { continue };
            let Some(automation) = project.automation(id) else { continue };
            if !self.motions.list.iter().any(|m| m.target == automation.target) {
                let at = (tick - clip.start as f64).min(clip.length as f64) + clip.offset as f64;
                self.moving.insert(automation.target.clone(), automation.value_at(at));
            }
        }
    }

    pub fn shown(&self, target: &zestloops_model::ParamTarget) -> Option<crate::params::Param> {
        let param = crate::params::get(self.project(), &self.controller.plugins, target)?;
        let value = self.moving.get(target).map_or(param.value, |v| param.spec.clamp(*v));
        Some(crate::params::Param { value, ..param })
    }

    fn read_meters(&mut self) {
        let project = self.history.project();
        let channels = project.channels.iter().map(|c| (MeterKey::Channel(c.id), self.controller.channel_meter(c.id)));
        let tracks = project.tracks.iter().map(|t| (MeterKey::Track(t.id), self.controller.track_meter(t.id)));
        let fresh: Vec<_> = channels.chain(tracks).filter_map(|(key, m)| Some((key, m?.take()))).collect();
        self.meters.retain(|key, _| fresh.iter().any(|f| f.0 == *key));
        for (key, (left, right)) in fresh {
            let known = self.meters.entry(key).or_default();
            known.0 = left.max(known.0 * FALL);
            known.1 = right.max(known.1 * FALL);
        }
    }

    fn poll_scan(&mut self) {
        let Some(scan) = &self.scan else { return };
        let mut done = None;
        loop {
            match scan.messages.try_recv() {
                Ok(ScanMessage::Progress { completed, total }) => self.scan_progress = Some((completed, total)),
                Ok(ScanMessage::Complete { plugins }) => done = Some(plugins),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if done.is_none() {
                        self.scan = None;
                        self.scan_progress = None;
                        self.error("The plugin scan stopped before it was done");
                        return;
                    }
                    break;
                }
            }
        }
        if let Some(plugins) = done {
            self.scan = None;
            self.scan_progress = None;
            self.catalog = zestloops_link::without_duplicates(plugins);
            self.devices = crate::browser::list_devices(&self.catalog);
            if !self.options.isolated {
                settings::save_catalog(&self.catalog);
            }
            self.toast(format!("Found {} plugins", self.catalog.len()));
        }
    }

    fn follow_commands(&mut self) -> Vec<Task<Message>> {
        let mut wanted: Vec<String> = self.remote.iter().flat_map(|r| r.try_iter()).collect();
        wanted.extend(self.poll_bay());
        let messages: Vec<Message> = wanted.iter().filter_map(|id| self.run(id)).collect();
        messages.into_iter().map(|message| self.update(message)).collect()
    }

    fn poll_bay(&mut self) -> Vec<String> {
        let mut actions = Vec::new();
        let events: Vec<BayEvent> = self.bay.iter().flat_map(|bay| bay.events.try_iter()).collect();
        for event in events {
            match event {
                BayEvent::Running(running) => {
                    self.bay_running = running;
                    if running {
                        self.linked_at = Instant::now();
                        self.send_tempo();
                        self.ask_sessions();
                    }
                }
                BayEvent::Failed(message) => log::warn!("ZestBay: {message}"),
                BayEvent::Sessions { current, names } => self.sessions_known(current, names),
                BayEvent::Moved { ticket, names } => self.moved_to_bay(ticket, names),
                BayEvent::Action(id) => actions.push(id),
            }
        }
        actions
    }
}
