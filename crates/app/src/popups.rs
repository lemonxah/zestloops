use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, mouse_area, opaque, pin, row, scrollable, space, stack, text_input};
use iced::{Alignment, Element, Length, Point, Size, Theme};
use zestloops_engine::PluginOwner;
use zestloops_model::chords::{PROGRESSIONS, spelled};
use zestloops_model::edit::COLORS;
use zestloops_model::note_tools::{NoteTool, Property};
use zestloops_model::{Channel, ChannelId, ClipId, ClipSource, Device, LaneId, ParamTarget, SlotId, Tick, TrackId, TrackSource};

use crate::app::App;
use crate::automate::Goal;
use crate::browser::{device_groups, row_button};
use crate::icons::icon;
use crate::kit::{SMALL, TEXT, label, text_width};
use crate::mixer::source_name;
use crate::message::{BrowserAct, EditorAct, DeviceChoice, Message, MotionAct, Naming, NotesAct, PatchAct, Popup, PresetChoice, ScriptAct, SettingsAct, SongAct};
use crate::params;
use crate::patch_view::Pick;
use crate::theme::{self, Look, colors, rgb};

const WIDTH: f32 = 240.0;
const WIDEST: f32 = 460.0;
const AROUND: f32 = 60.0;
const ITEM: f32 = 29.0;

pub enum Item {
    Act(&'static str, String, Option<Message>),
    Gap,
    Colours(Naming, u32),
    Title(String),
}

pub fn act(icon: &'static str, name: impl Into<String>, message: Message) -> Item {
    Item::Act(icon, name.into(), Some(message))
}

fn act_if(icon: &'static str, name: impl Into<String>, on: bool, message: Message) -> Item {
    Item::Act(icon, name.into(), on.then_some(message))
}

fn width_of(items: &[Item]) -> f32 {
    let one = |item: &Item| match item {
        Item::Act(_, name, _) => text_width(name, TEXT),
        Item::Title(name) => text_width(name, SMALL),
        _ => 0.0,
    };
    items.iter().map(|i| one(i) + AROUND).fold(WIDTH, f32::max).min(WIDEST).ceil()
}

fn height_of(items: &[Item]) -> f32 {
    let one = |item: &Item| match item {
        Item::Act(..) => ITEM,
        Item::Gap => 9.0,
        Item::Colours(..) => 54.0,
        Item::Title(_) => 24.0,
    };
    items.iter().map(one).sum::<f32>() + 14.0
}

fn item_view<'a>(item: Item) -> Element<'a, Message> {
    let c = colors();
    match item {
        Item::Act(symbol, name, message) => {
            let color = if message.is_some() { c.text } else { c.faint };
            let content = row![icon(symbol, 14.0, if message.is_some() { c.soft } else { c.faint }), label(name, TEXT, color).wrapping(Wrapping::None)]
                .spacing(9)
                .align_y(Alignment::Center);
            button(content)
                .padding([5, 9])
                .width(Length::Fill)
                .height(ITEM)
                .style(theme::button_style(Look::Row))
                .on_press_maybe(message)
                .into()
        }
        Item::Gap => container(space::horizontal().height(1)).padding([4, 0]).width(Length::Fill).height(9).center_y(9).into(),
        Item::Title(name) => container(label(name, SMALL, c.muted).wrapping(Wrapping::None)).padding([5, 9]).height(24).into(),
        Item::Colours(what, current) => container(swatches(&what, current)).padding([4, 9]).height(54).into(),
    }
}

pub fn swatches<'a>(what: &Naming, current: u32) -> Element<'a, Message> {
    let c = colors();
    let swatch = |color: u32| {
        let style = move |_: &Theme, _: button::Status| button::Style {
            background: Some(rgb(color).into()),
            border: theme::border(if color == current { c.text } else { c.line }, 5.0),
            ..button::Style::default()
        };
        button(space::horizontal()).width(28).height(18).style(style).on_press(Message::Colour(what.clone(), color)).into()
    };
    let rows = COLORS.chunks(6).map(|colors| row(colors.iter().map(|c| swatch(*c))).spacing(6).into());
    column(rows).spacing(6).into()
}

fn progression_items(root: u8) -> Vec<Item> {
    let section = |(name, list): (&str, &'static [&'static str])| {
        let chords = list.iter().map(|text| act("song", spelled(text, root), Message::Notes(NotesAct::Progression(text))));
        std::iter::once(Item::Title(name.into())).chain(chords).collect::<Vec<_>>()
    };
    PROGRESSIONS.into_iter().flat_map(section).collect()
}

fn note_tool_items(at: Point) -> Vec<Item> {
    let tool = |icon, name: &str, tool| act(icon, name, Message::Notes(NotesAct::Apply(tool)));
    vec![
        tool("right", "Extend to the next note", NoteTool::Legato),
        tool("cut", "Chop at the snap length", NoteTool::Chop),
        tool("link", "Join notes that touch", NoteTool::Glue),
        Item::Gap,
        tool("curve", "Strum chords", NoteTool::Strum),
        tool("up", "Arpeggio up", NoteTool::ArpeggioUp),
        tool("down", "Arpeggio down", NoteTool::ArpeggioDown),
        tool("steps", "Arpeggio up and down", NoteTool::ArpeggioUpDown),
        Item::Gap,
        tool("left", "Reverse in time", NoteTool::Reverse),
        tool("refresh", "Turn upside down", NoteTool::Mirror),
        tool("piano", "Move into the scale", NoteTool::IntoScale),
        tool("curve", "Make slide notes, or plain ones again", NoteTool::Slide),
        tool("close", "Mute, or let them play again", NoteTool::Mute),
        act("knob", "Humanise", Message::Notes(NotesAct::Humanise)),
        act("up", "An octave up", Message::Notes(NotesAct::Transpose(12))),
        act("down", "An octave down", Message::Notes(NotesAct::Transpose(-12))),
        Item::Gap,
        act("song", "Chord progressions", Message::OpenPopup(Popup::Progressions, at)),
        act("pencil", "Scripts", Message::Script(ScriptAct::Open)),
    ]
}

fn out_name(number: u8, is_mono: bool) -> String {
    let first = number as usize * 2 + 1;
    if is_mono { format!("{}", number + 1) } else { format!("{first} and {}", first + 1) }
}

impl App {
    fn patch_items(&self) -> Vec<Item> {
        let act_ = Message::Patch;
        match self.pick {
            Pick::Part(_) => vec![
                Item::Title(self.picked_part().map(|p| self.owner_title(p)).unwrap_or_default()),
                act("copy", "Copy", act_(PatchAct::Copy)),
                act("cut", "Remove its wires", act_(PatchAct::Loosen)),
                act("trash", "Remove", act_(PatchAct::Remove)),
            ],
            Pick::Wire(_) => vec![act("trash", "Remove the wire", act_(PatchAct::Remove))],
            Pick::Nothing => Vec::new(),
        }
    }

    fn preset_items(&self, owner: PluginOwner) -> Vec<Item> {
        let Some(kind) = self.preset_kind(owner) else { return Vec::new() };
        let choose = |name: &str, choice| act("knob", name, Message::Preset(owner, choice));
        let names: Vec<&str> = match owner.device(self.project()) {
            Some(Device::Patch(patch)) => crate::patches::names(patch.plays).collect(),
            _ => zestloops_dsp::presets(&kind).iter().map(|p| p.name).collect(),
        };
        let mut items: Vec<Item> = names.into_iter().enumerate().map(|(i, name)| choose(name, PresetChoice::Factory(i))).collect();
        let bay = self.bay_preset_names(owner);
        if !bay.is_empty() {
            items.push(Item::Title("From ZestBay".into()));
            items.extend(bay.iter().map(|name| choose(name, PresetChoice::Bay(name.clone()))));
        }
        let own = self.own_presets(&kind);
        if !own.is_empty() {
            items.push(Item::Title("Your presets".into()));
            items.extend(own.iter().map(|name| choose(name, PresetChoice::Own(name.clone()))));
            items.push(Item::Title("Delete".into()));
            items.extend(own.iter().map(|name| act("trash", name, Message::RemovePreset(owner, name.clone()))));
        }
        items.push(Item::Gap);
        items.push(act("plus", "Save as a preset", Message::Rename(Naming::Preset(owner))));
        items
    }

    fn load_items(&self) -> Vec<Item> {
        let loads = self.controller.plugins.loads();
        if loads.is_empty() {
            return vec![Item::Title("No plugins are loaded".into())];
        }
        let mut items = vec![Item::Title("Time each plugin takes".into())];
        items.extend(loads.into_iter().take(24).map(|(owner, load)| {
            let open = match owner {
                PluginOwner::Channel(id) | PluginOwner::ChannelPart(id, _) => Message::OpenChannel(id),
                PluginOwner::Slot(id) | PluginOwner::SlotPart(id, _) => Message::OpenSlot(id),
            };
            act("plug", format!("{:.1}%  {}", load * 100.0, self.owner_title(owner)), open)
        }));
        items
    }

    fn history_items(&self) -> Vec<Item> {
        let (undo, redo) = self.history.labels();
        let shown = undo.len().min(24);
        let mut items = vec![Item::Title("Click a step to go to it".into())];
        if shown == undo.len() {
            items.push(act_if("minus", "Start", shown > 0, Message::HistoryTo(-(shown as i32))));
        }
        for (i, label) in undo.iter().enumerate().skip(undo.len() - shown) {
            let back = undo.len() - 1 - i;
            items.push(act(if back == 0 { "right" } else { "minus" }, *label, Message::HistoryTo(-(back as i32))));
        }
        items.extend(redo.iter().take(24).enumerate().map(|(i, label)| act("redo", *label, Message::HistoryTo(i as i32 + 1))));
        items
    }

    fn template_items(&self) -> Vec<Item> {
        let name = |path: &std::path::Path| path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let templates = self.templates();
        let mut items = vec![Item::Title("Start a new project from".into())];
        items.extend(templates.iter().map(|p| act("song", name(p), Message::NewFrom(p.clone()))));
        if self.zestkeys_band().is_some() {
            items.push(act("keys", "ZestKeys band", Message::NewBand));
        }
        items.push(act("plus", "Save this project as a template", Message::Rename(Naming::Template)));
        if !templates.is_empty() {
            items.push(Item::Title("Delete".into()));
            items.extend(templates.iter().map(|p| act("trash", name(p), Message::RemoveTemplate(p.clone()))));
        }
        items
    }

    fn version_items(&self) -> Vec<Item> {
        let mut items = vec![Item::Title("Copies made at each save, newest first".into())];
        for (number, path) in self.versions() {
            let age = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            let age = match age.map(|a| a.as_secs() / 60) {
                Some(0) => "just now".to_string(),
                Some(minutes @ 1..=119) => format!("{minutes} min ago"),
                Some(minutes @ 120..=2879) => format!("{} hours ago", minutes / 60),
                Some(minutes) => format!("{} days ago", minutes / 1440),
                None => String::new(),
            };
            items.push(act("refresh", format!("Version {number}, {age}"), Message::OpenVersion(path)));
        }
        items
    }

    fn track_preset_items(&self, id: TrackId) -> Vec<Item> {
        let own = self.own_presets(crate::presets::TRACKS);
        let mut items = vec![Item::Title("Effects and levels of a mixer track".into())];
        items.extend(own.iter().map(|name| act("mixer", name, Message::TrackPreset(id, name.clone()))));
        items.push(act("plus", "Save this track as a preset", Message::Rename(Naming::TrackPreset(id))));
        if !own.is_empty() {
            items.push(Item::Title("Delete".into()));
            items.extend(own.iter().map(|name| act("trash", name, Message::RemoveTrackPreset(name.clone()))));
        }
        items
    }

    fn file_items(&self, at: Point) -> Vec<Item> {
        let mut items = vec![
            act("plus", "New", Message::New),
            act("copy", "Templates", Message::OpenPopup(Popup::Templates, at)),
            act("folder", "Open", Message::Open),
            act("down", "Save", Message::Save),
            act("down", "Save as", Message::SaveAs),
            act_if("folder", "Older versions", self.path.is_some(), Message::OpenPopup(Popup::Versions, at)),
            act("undo", "History", Message::OpenPopup(Popup::History, at)),
            Item::Gap,
            act("wave", "Export sound", Message::ShowExport),
            act("piano", "Export the pattern as MIDI", Message::ExportMidi),
            act("piano", "Import MIDI", Message::ImportMidi),
            act("song", "Export as DAWproject", Message::ExportSong),
            Item::Gap,
            act("gear", "Settings", Message::ShowSettings),
            act("keys", "Keys", Message::ShowKeys),
            act("piano", "MIDI controls", Message::ShowMidi),
        ];
        if crate::settings::autosave_path().exists() && !self.options.isolated {
            items.push(act("refresh", "Open the automatic copy", Message::OpenAutosave));
        }
        if !self.settings.recent.is_empty() {
            items.push(Item::Title("Recent projects".into()));
            for path in &self.settings.recent {
                let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                items.push(act("song", name, Message::OpenPath(path.clone())));
            }
        }
        items
    }

    fn param_items(&self, target: &ParamTarget) -> Vec<Item> {
        let param = params::get(self.project(), &self.controller.plugins, target);
        let title = param.as_ref().map_or_else(String::new, |p| format!("{}: {}", p.name, p.text()));
        let default = param.map_or(0.0, |p| p.spec.default);
        let known = self.project().automations.iter().find(|a| a.target == *target).map(|a| a.id);
        let mut items = vec![
            Item::Title(title),
            act("pencil", "Type a value", Message::TypeValue(target.clone())),
            act("undo", "Default value", Message::ParamOnce(target.clone(), default)),
        ];
        if params::can_automate(target) {
            items.push(act("curve", "Automate in the song", Message::Automate(target.clone())));
            items.push(act("curve", "Automate in this pattern", Message::Motion(MotionAct::AddMove(target.clone()))));
        }
        if params::can_modulate(target) {
            items.push(act("wave", "Add a modulator", Message::Motion(MotionAct::Add(target.clone()))));
        }
        if let Some(id) = known {
            items.push(act("trash", "Remove the automation", Message::RemoveAutomation(id)));
        }
        if params::can_automate(target) {
            items.push(Item::Gap);
            items.push(act("keys", "Link to a MIDI control", Message::Learn(target.clone())));
            if let Some(link) = self.project().controls.iter().find(|c| c.target == *target) {
                let name = format!("Remove the link to control {}", link.controller);
                items.push(act("close", name, Message::Unlink(target.clone())));
            }
        }
        items
    }

    fn channel_items(&self, id: ChannelId) -> Vec<Item> {
        let Some(channel) = self.project().channel(id) else { return Vec::new() };
        let what = Naming::Channel(id);
        let at = self.popup.as_ref().map_or(Point::ORIGIN, |p| p.1);
        let cut = if channel.cut == 0 { "Cut group".into() } else { format!("Cut group: {}", channel.cut) };
        let group = if channel.group.is_empty() { "Group".into() } else { format!("Group: {}", channel.group) };
        let also = match channel.also.len() {
            0 => "Play other channels too".into(),
            n => format!("Play other channels too: {n}"),
        };
        let mut items = vec![
            Item::Title(channel.name.clone()),
            act("pencil", "Rename", Message::Rename(what.clone())),
            Item::Colours(what, channel.color),
            act("keys", "Open the notes", Message::OpenNotes(id)),
            act("knob", "Open the instrument", Message::OpenChannel(id)),
            act("plus", "Add an effect", Message::OpenPopup(Popup::AddChannelEffect(id), at)),
            act("mixer", "Give it its own mixer track", Message::RouteToNewTrack(id)),
        ];
        if self.outs_of(channel).0 > 1 {
            items.push(act("mixer", "Its other outputs", Message::OpenPopup(Popup::Outs(id), at)));
        }
        items.extend([
            act("cut", cut, Message::OpenPopup(Popup::CutGroup(id), at)),
            act("link", also, Message::OpenPopup(Popup::PlayAlso(id), at)),
            act("copy", "Copy the channel", Message::CloneChannel(id)),
            Item::Gap,
            act("steps", "Fill, spread or random steps", Message::OpenPopup(Popup::Fill(id), at)),
            act("folder", group, Message::OpenPopup(Popup::Group(id), at)),
            act("left", "Shift one step left", Message::ShiftSteps(id, -1)),
            act("right", "Shift one step right", Message::ShiftSteps(id, 1)),
            act("close", "Clear the notes", Message::ClearSteps(id)),
            Item::Gap,
            act("up", "Move up", Message::MoveChannel(id, -1)),
            act("down", "Move down", Message::MoveChannel(id, 1)),
            act("trash", "Remove the channel", Message::RemoveChannel(id)),
        ]);
        items
    }

    fn outs_of(&self, channel: &Channel) -> (u8, bool, bool) {
        let plugin = self.controller.plugins.get(PluginOwner::Channel(channel.id));
        plugin.map_or((0, false, false), |p| (p.output_groups(channel) as u8, p.has_mono_outs(channel), p.outputs() % 2 == 0))
    }

    fn outs_items(&self, id: ChannelId) -> Vec<Item> {
        let Some(channel) = self.project().channel(id) else { return Vec::new() };
        let at = self.popup.as_ref().map_or(Point::ORIGIN, |p| p.1);
        let (count, is_mono, has_choice) = self.outs_of(channel);
        let item = |number: u8| {
            let track = channel.outs.iter().find(|o| o.number == number).and_then(|o| self.project().track(o.track));
            let name = track.map_or("off", |t| &t.name);
            let symbol = if track.is_some() { "right" } else { "minus" };
            act(symbol, format!("{}: {name}", out_name(number, is_mono)), Message::OpenPopup(Popup::OutTo(id, number), at))
        };
        let mut items = vec![
            Item::Title(format!("Other outputs of {}", channel.name)),
            act("plus", "A mixer track for each one", Message::SeparateOuts(id, count)),
        ];
        if has_choice {
            items.push(act(if is_mono { "check" } else { "minus" }, "Every output is mono", Message::MonoOuts(id)));
        }
        items.push(Item::Gap);
        items.extend((1..count).map(item));
        items
    }

    fn out_items(&self, id: ChannelId, number: u8) -> Vec<Item> {
        let Some(channel) = self.project().channel(id) else { return Vec::new() };
        let now = channel.outs.iter().find(|o| o.number == number).map(|o| o.track);
        let item = |name: String, track: Option<TrackId>| {
            act(if now == track { "right" } else { "minus" }, name, Message::SetOut(id, number, track))
        };
        let title = Item::Title(format!("Output {} goes to", out_name(number, self.outs_of(channel).1)));
        let tracks = self.project().tracks.iter().map(|t| item(t.name.clone(), Some(t.id)));
        [title, item("Off".into(), None)].into_iter().chain(tracks).collect()
    }

    fn fill_items(&self, id: ChannelId) -> Vec<Item> {
        let mut items = vec![Item::Title("Every".into())];
        items.extend([2, 3, 4, 6, 8].map(|n| act("steps", format!("{n} steps"), Message::FillSteps(id, n))));
        items.push(Item::Title("Spread evenly".into()));
        items.extend([3, 5, 7, 9, 11, 13].map(|n| act("steps", format!("{n} hits over the pattern"), Message::Spread(id, n))));
        items.push(Item::Title("Random".into()));
        for (name, amount) in [("A few steps", 0.2), ("Some steps", 0.4), ("Many steps", 0.7)] {
            items.push(act("refresh", name, Message::RandomSteps(id, amount)));
        }
        items.push(act("knob", "Velocities of the notes", Message::RandomLevels(id)));
        let pattern = self.current_pattern();
        let now = pattern.repeats.get(&id).copied();
        items.push(Item::Title("Play only the first steps and repeat them".into()));
        items.push(act(if now.is_none() { "check" } else { "steps" }, "The whole pattern", Message::RepeatSteps(id, None)));
        for steps in [3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 15, 16, 24, 32].into_iter().filter(|s| *s < pattern.steps) {
            let symbol = if now == Some(steps) { "check" } else { "steps" };
            items.push(act(symbol, format!("{steps} steps"), Message::RepeatSteps(id, Some(steps))));
        }
        items
    }

    fn group_items(&self, id: ChannelId) -> Vec<Item> {
        let own = self.project().channel(id).map(|c| c.group.clone()).unwrap_or_default();
        let item = |name: String, group: String| {
            act(if group == own { "right" } else { "minus" }, name, Message::Group(id, group))
        };
        let mut items = vec![Item::Title("The rack can show one group at a time".into()), item("None".into(), String::new())];
        items.extend(self.groups().into_iter().map(|g| item(g.clone(), g)));
        items.push(act("plus", "New group", Message::Rename(Naming::Group(id))));
        items
    }

    fn property_items(&self, steps: bool) -> Vec<Item> {
        let chosen = if steps { self.rack_graph } else { Some(self.notes.property) };
        let item = |property: Option<Property>| {
            let mark = if property == chosen { "check" } else { "minus" };
            let message = match property {
                _ if steps => Message::RackGraph(property),
                Some(property) => Message::Notes(NotesAct::Property(property)),
                None => Message::Nothing,
            };
            act(mark, property.map_or("Steps only", Property::name), message)
        };
        steps.then(|| item(None)).into_iter().chain(Property::all().map(|p| item(Some(p)))).collect()
    }

    fn arrangement_items(&self) -> Vec<Item> {
        let project = self.project();
        let song = Message::Song;
        let mut names: Vec<(String, bool)> = project.arrangements.iter().map(|a| (a.name.clone(), false)).collect();
        names.push((project.arrangement.clone(), true));
        names.sort();
        let mut items = vec![Item::Title("Arrangements of this project".into())];
        items.extend(names.into_iter().map(|(name, on)| {
            act(if on { "right" } else { "minus" }, name.clone(), song(SongAct::Arrangement(name)))
        }));
        items.push(Item::Gap);
        items.push(act("plus", "New empty arrangement", song(SongAct::AddArrangement(false))));
        items.push(act("copy", "Copy this arrangement", song(SongAct::AddArrangement(true))));
        items.push(act("pencil", "Rename", Message::Rename(Naming::Arrangement)));
        items.push(act_if("trash", "Remove this arrangement", !project.arrangements.is_empty(), song(SongAct::RemoveArrangement)));
        items
    }

    fn ruler_items(&self, tick: Tick) -> Vec<Item> {
        let song = Message::Song;
        let map = self.project().meter_map();
        let at = map.nearest_bar(tick as f64);
        let mut items = vec![
            Item::Title(format!("Bar {}", map.bar_number(at as f64) + 1)),
            act("right", "Go here", song(SongAct::Seek(at as f64))),
            act("flag", "Add a marker", song(SongAct::MarkerAt(at))),
            act_if("close", "Clear the loop", self.project().loop_region.is_some(), song(SongAct::Loop(None))),
            act(if self.settings.punches { "check" } else { "minus" }, "Record only inside the loop", Message::Settings(SettingsAct::Punches(!self.settings.punches))),
            Item::Title("Time signature from here on".into()),
        ];
        for (beats, unit) in [(2, 4), (3, 4), (4, 4), (5, 4), (7, 4), (6, 8), (7, 8), (9, 8), (12, 8)] {
            let meter = zestloops_model::Meter::new(beats, unit);
            let on = map.at(at as f64).meter == meter;
            items.push(act(if on { "right" } else { "minus" }, format!("{beats}/{unit}"), song(SongAct::MeterAt(at, Some(meter)))));
        }
        if self.project().meters.iter().any(|m| m.tick == at) {
            items.push(act("trash", "Remove the change here", song(SongAct::MeterAt(at, None))));
        }
        items
    }

    fn cut_items(&self, id: ChannelId) -> Vec<Item> {
        let Some(channel) = self.project().channel(id) else { return Vec::new() };
        let name = |group: u8| if group == 0 { "None".to_string() } else { format!("Group {group}") };
        let item = |group: u8| act(if group == channel.cut { "right" } else { "minus" }, name(group), Message::CutGroup(id, group));
        let title = Item::Title("Channels of a group silence each other".into());
        std::iter::once(title).chain((0..=8).map(item)).collect()
    }

    fn also_items(&self, id: ChannelId) -> Vec<Item> {
        let Some(channel) = self.project().channel(id) else { return Vec::new() };
        let others = self.project().channels.iter().filter(|c| c.id != id);
        let item = |other: &zestloops_model::Channel| {
            let on = channel.also.contains(&other.id);
            act(if on { "right" } else { "minus" }, other.name.clone(), Message::PlayAlso(id, other.id))
        };
        std::iter::once(Item::Title(format!("Notes of {} also play", channel.name))).chain(others.map(item)).collect()
    }

    fn track_items(&self, id: TrackId, at: Point) -> Vec<Item> {
        let Some(track) = self.project().track(id) else { return Vec::new() };
        let what = Naming::Track(id);
        let is_master = id == self.project().master().id;
        vec![
            Item::Title(track.name.clone()),
            act("pencil", "Rename", Message::Rename(what.clone())),
            Item::Colours(what, track.color),
            act_if("link", "Send the selected channel here", self.channel.is_some(), match self.channel {
                Some(channel) => Message::RouteChannel(channel, id),
                None => Message::Nothing,
            }),
            act("mixer", "Track presets", Message::OpenPopup(Popup::TrackPresets(id), at)),
            match track.frozen {
                Some(_) => act("power", "Unfreeze: play the devices again", Message::Unfreeze(id)),
                None => act_if("wave", "Freeze: play a recording to save load", !is_master, Message::RenderTrack(id, true)),
            },
            act_if("wave", "Render to an audio clip", !is_master, Message::RenderTrack(id, false)),
            act_if("link", "Move the plugins to ZestBay", self.can_move_to_bay(id), Message::MoveToBay(id)),
            act_if("copy", "Duplicate", !is_master, Message::CloneTrack(id)),
            act("plus", "Add a mixer track", Message::AddTrack),
            act_if("trash", "Remove the mixer track", !is_master, Message::RemoveTrack(id)),
        ]
    }

    fn slot_items(&self, id: SlotId) -> Vec<Item> {
        let Some(slot) = self.project().slot(id) else { return Vec::new() };
        let pattern = self.current_pattern();
        let is_limited = slot.only_in.contains(&pattern.id);
        let mut items = vec![
            Item::Title(params::device_name(&slot.device)),
            act("knob", "Open", Message::OpenSlot(id)),
            act("power", "Switch on or off", Message::ToggleSlot(id)),
            act("up", "Move up", Message::MoveSlot(id, -1)),
            act("down", "Move down", Message::MoveSlot(id, 1)),
            act("trash", "Remove", Message::RemoveSlot(id)),
            Item::Title(self.limit_text(slot).unwrap_or_else(|| "Works in every pattern".into())),
            act(if is_limited { "check" } else { "minus" }, format!("Only while {} plays", pattern.name), Message::LimitSlot(id, pattern.id)),
        ];
        items.extend((!slot.only_in.is_empty()).then(|| act("refresh", "In every pattern", Message::FreeSlot(id))));
        items
    }

    fn clip_items(&self, id: ClipId) -> Vec<Item> {
        let Some(clip) = self.project().clips.iter().find(|c| c.id == id) else { return Vec::new() };
        let song = Message::Song;
        let is_audio = matches!(clip.source, ClipSource::Audio { .. });
        let mut items = vec![
            Item::Title(self.source_name(clip.source).0),
            act("folder", if is_audio { "Pitch, length and fades" } else { "Open" }, song(SongAct::Open(id))),
            act("power", if clip.mute { "Switch on" } else { "Mute" }, song(SongAct::ToggleMute(id))),
            act("copy", "Duplicate", song(SongAct::Duplicate)),
        ];
        if let ClipSource::Pattern(pattern) = clip.source {
            items.push(act("steps", "Make a separate pattern", song(SongAct::MakeUnique(id))));
            items.push(act("pencil", "Rename the pattern", Message::Rename(Naming::Pattern(pattern))));
            let at = self.popup.as_ref().map_or(Point::ORIGIN, |p| p.1);
            items.push(act("knob", "Add an effect for this pattern", Message::OpenPopup(Popup::AddPatternEffect(pattern), at)));
        }
        match clip.source {
            ClipSource::Automation(id) => items.push(act("wave", "Draw with a formula", Message::Formula(id))),
            _ => items.push(act("wave", "Render to audio", Message::Bounce(id))),
        }
        if !self.project().takes_beside(id).is_empty() {
            items.push(act("check", "Hear this take here", song(SongAct::HearTake(id))));
        }
        if let ClipSource::Audio { track, sample, .. } = clip.source {
            items.push(act("wave", "Edit the sound", Message::Editor(EditorAct::Open(sample))));
            if crate::stems::is_possible() {
                items.push(act_if("cut", "Drums, bass, vocals, rest", !self.is_separating, Message::Separate(id)));
            }
            items.push(Item::Title("Mixer track".into()));
            for option in self.project().tracks.iter().take(12) {
                let symbol = if option.id == track { "right" } else { "minus" };
                items.push(act(symbol, option.name.clone(), Message::RouteClip(id, option.id)));
            }
        }
        items.push(Item::Gap);
        items.push(act("trash", "Delete", song(SongAct::Delete)));
        items
    }

    fn add_items(&self, place: Option<(LaneId, Tick)>) -> Vec<Item> {
        let at = self.popup.as_ref().map_or(Point::ORIGIN, |p| p.1);
        let song = Message::Song;
        let title = match place {
            Some((_, start)) => format!("Add at bar {}", self.project().meter_map().bar_number(start as f64) + 1),
            None => "Add to the song".into(),
        };
        let mut items = vec![Item::Title(title), act("curve", "Automation", Message::OpenPopup(Popup::Automate(Goal::Song(place)), at))];
        match place {
            Some((lane, start)) => {
                let (name, _) = self.source_name(self.song.brush);
                items.push(act("steps", format!("Clip: {name}"), song(SongAct::Add { lane, start })));
                items.push(act("flag", "Marker", song(SongAct::MarkerAt(start))));
            }
            None => {
                items.push(act("song", "Song track", Message::AddLane));
                items.push(act("flag", "Marker at the playhead", song(SongAct::AddMarker)));
            }
        }
        items
    }

    fn lane_items(&self, id: LaneId) -> Vec<Item> {
        let Some(lane) = self.project().lanes.iter().find(|l| l.id == id) else { return Vec::new() };
        let what = Naming::Lane(id);
        let song = Message::Song;
        let first = self.project().lanes[0].id == id;
        vec![
            Item::Title(lane.name.clone()),
            act("pencil", "Rename", Message::Rename(what.clone())),
            Item::Colours(what, lane.color),
            act("power", if lane.mute { "Switch on" } else { "Mute" }, song(SongAct::MuteLane(id))),
            act("select", if lane.locked { "Unlock the clips" } else { "Lock the clips" }, song(SongAct::LockLane(id))),
            act_if("right", if lane.inside { "Take out of the group" } else { "Put into the track above" }, !first, song(SongAct::NestLane(id))),
            act_if("folder", if lane.folded { "Show the tracks inside" } else { "Hide the tracks inside" }, self.project().has_inside(id), song(SongAct::FoldLane(id))),
            act("up", "Move up", song(SongAct::MoveLane(id, -1))),
            act("down", "Move down", song(SongAct::MoveLane(id, 1))),
            Item::Gap,
            act("plus", "Add a song track", Message::AddLane),
            act_if("trash", "Remove the song track", self.project().lanes.len() > 1, Message::RemoveLane(id)),
        ]
    }

    fn source_items(&self, id: TrackId) -> Vec<Item> {
        let now = self.project().track(id).and_then(|t| t.source.clone());
        let is_quiet = self.project().track(id).is_some_and(|t| t.quiet_in);
        let hear = act(if is_quiet { "minus" } else { "check" }, "Hear it on this track", Message::HearInput(id));
        let mut items = vec![hear, Item::Gap, Item::Title("The sound comes from".into())];
        items.extend(self.end_items("Inputs and programs", &now, &|source| Message::TrackSource(id, source)));
        items
    }

    fn insert_items(&self, id: SlotId, is_send: bool) -> Vec<Item> {
        let slot = self.project().slot(id);
        let now = slot.and_then(|s| if is_send { s.goes_to.clone() } else { s.comes_from.clone() });
        let title = if is_send { "Send the sound to" } else { "The sound comes back from" };
        let mut items = vec![Item::Title(title.into())];
        let others = if is_send { "Outputs and programs" } else { "Inputs and programs" };
        items.extend(self.end_items(others, &now, &|end| Message::InsertEnd(id, is_send, end)));
        items
    }

    fn end_items(&self, others: &'static str, now: &Option<TrackSource>, message: &dyn Fn(Option<TrackSource>) -> Message) -> Vec<Item> {
        let item = |source: Option<TrackSource>| {
            let name = source.as_ref().map_or("Connected by hand".into(), source_name);
            act(if source == *now { "right" } else { "minus" }, name, message(source))
        };
        let mut items = vec![item(None)];
        let is_heard = |g: &&zestloops_audio::Group| g.ports.first().is_some_and(|p| p.rsplit(':').next().is_some_and(|p| p.starts_with("monitor")));
        let (heard, played): (Vec<_>, Vec<_>) = self.sources.iter().partition(is_heard);
        let titled = |title: &'static str, list: Vec<_>| list.into_iter().enumerate().map(move |(i, g)| ((i == 0).then_some(title), g));
        for (title, group) in titled(others, played).chain(titled("What an output plays", heard)) {
            items.extend(title.map(|t| Item::Title(t.into())));
            let source = |left, right| Some(TrackSource { name: group.name.clone(), left, right });
            match group.ports.len() {
                0 => {}
                1 => items.push(item(source(0, 0))),
                count => {
                    items.extend((0..count / 2).map(|i| item(source(i * 2, i * 2 + 1))));
                    items.extend((0..count).map(|i| item(source(i, i))));
                }
            }
        }
        items
    }

    fn marker_items(&self, tick: Tick) -> Vec<Item> {
        let name = self.project().markers.iter().find(|m| m.tick == tick).map(|m| m.name.clone());
        vec![
            Item::Title(name.unwrap_or_default()),
            act("right", "Go here", Message::Song(SongAct::Seek(tick as f64))),
            act("pencil", "Rename", Message::Rename(Naming::Marker(tick))),
            act("trash", "Remove the marker", Message::Song(SongAct::RemoveMarker(tick))),
        ]
    }

    fn pattern_items(&self) -> Vec<Item> {
        let pattern = self.current_pattern();
        let id = pattern.id;
        let what = Naming::Pattern(id);
        let at = self.popup.as_ref().map_or(Point::ORIGIN, |p| p.1);
        vec![
            Item::Title(pattern.name.clone()),
            act("pencil", "Rename", Message::Rename(what.clone())),
            Item::Colours(what, pattern.color),
            act("plus", "New pattern", Message::NamePattern),
            act("plus", "Insert a pattern before this one", Message::InsertPattern(id)),
            act("copy", "Copy the pattern", Message::ClonePattern(id)),
            act_if("steps", "Split by channel", pattern.notes.len() > 1, Message::SplitPattern(id)),
            act("piano", "Transpose", Message::Rename(Naming::Transpose(id))),
            act("knob", "Add an effect for this pattern", Message::OpenPopup(Popup::AddPatternEffect(id), at)),
            act_if("piano", "Write what was just played into a new pattern", !self.played.is_empty(), Message::WritePlayed),
            Item::Gap,
            act("song", "Select it in the song", Message::SelectPattern(id)),
            act("up", "Move up in the list", Message::MovePattern(id, -1)),
            act("down", "Move down in the list", Message::MovePattern(id, 1)),
            act("trash", "Remove the pattern", Message::RemovePattern(id)),
        ]
    }

    fn route_items(&self, from: TrackId) -> Vec<Item> {
        let project = self.project();
        let Some(track) = project.track(from) else { return Vec::new() };
        let free = project.tracks.iter().filter(|t| {
            t.id != from && !track.sends.iter().any(|s| s.to == t.id) && !project.reaches(t.id, from)
        });
        let mut items = vec![Item::Title(format!("Send {} to", track.name))];
        items.extend(free.map(|t| act("right", t.name.clone(), Message::ToggleSend(from, t.id))));
        items
    }

    fn device_list<'a>(&'a self, instruments: bool, pick: impl Fn(DeviceChoice) -> Message) -> (Element<'a, Message>, f32) {
        let c = colors();
        let is_inside = matches!(self.popup, Some((Popup::AddPart(_), _)));
        let mut list = column![];
        let mut rows: f32 = 0.0;
        let open = std::collections::HashSet::from(["ZestKeys".to_string()]);
        let mut hidden = 0;
        for group in device_groups(&self.devices, &open, instruments, &self.plugin_search, 60) {
            hidden += group.count - group.devices.len();
            if group.devices.is_empty() {
                continue;
            }
            list = list.push(container(label(group.name, SMALL, c.muted)).padding([5, 9]).height(24));
            rows += 24.0;
            let fits = |d: &&crate::browser::Listed| !is_inside || !matches!(d.choice, DeviceChoice::Patch(_) | DeviceChoice::Pads | DeviceChoice::BuiltIn(zestloops_engine::insert::KIND));
            for device in group.devices.into_iter().filter(fits) {
                let (symbol, tint) = if device.is_built_in { ("knob", c.accent) } else { ("plug", c.midi) };
                list = list.push(row_button(symbol, tint, &device.name, device.detail.clone(), false, pick(device.choice.clone())));
                rows += 28.0;
            }
        }
        if hidden > 0 {
            list = list.push(container(label(format!("{hidden} more plugins. Type to search."), SMALL, c.muted)).padding([5, 9]));
            rows += 24.0;
        }
        let search = text_input("Search", &self.plugin_search)
            .on_input(Message::PluginSearch)
            .size(TEXT)
            .padding([5, 8])
            .style(theme::input);
        let height = (rows + 60.0).min(460.0);
        let list = scrollable(container(list).padding(iced::Padding { right: 10.0, ..Default::default() })).style(theme::scroll);
        (column![search, list.height(Length::Fill)].spacing(6).into(), height)
    }

    fn tag_items(&self, key: &str, name: &str) -> Vec<Item> {
        let known = self.settings.known_tags(key.starts_with(crate::settings::SOUND));
        let send = |act: BrowserAct| Message::Browser(act);
        let kept = self.settings.favourites.contains(key);
        let mut items = vec![
            Item::Title(name.into()),
            act("star", if kept { "Take off the favourites" } else { "Add to the favourites" }, send(BrowserAct::Favourite(key.into()))),
            Item::Title("Tags".into()),
        ];
        items.extend(known.into_iter().map(|tag| {
            let symbol = if self.settings.is_tagged(key, tag) { "check" } else { "minus" };
            act(symbol, tag, send(BrowserAct::Tag(key.into(), tag.into())))
        }));
        items.push(act("plus", "New tag", Message::Rename(Naming::Tag(key.into()))));
        items
    }

    pub fn popup_view<'a>(&'a self, popup: &'a Popup, at: Point) -> Element<'a, Message> {
        let mut width = WIDTH;
        let (content, height) = match popup {
            Popup::AddInstrument => self.device_list(true, |choice| Message::Instrument(None, choice)),
            Popup::ReplaceInstrument(id) => self.device_list(true, |choice| Message::Instrument(Some(*id), choice)),
            Popup::AddPart(plays) => self.device_list(*plays, |choice| Message::Patch(PatchAct::Add(choice, *plays))),
            Popup::AddEffect(track) => self.device_list(false, |choice| Message::Effect(*track, choice)),
            Popup::AddChannelEffect(id) => self.device_list(false, |choice| Message::ChannelEffect(*id, choice)),
            Popup::Automate(goal) => self.param_list(*goal),
            Popup::AddPatternEffect(id) => self.device_list(false, |choice| Message::PatternEffect(*id, choice)),
            other => {
                let items = match other {
                    Popup::File => self.file_items(at),
                    Popup::History => self.history_items(),
                    Popup::Load => self.load_items(),
                    Popup::ZestBay => self.bay_items(),
                    Popup::Templates => self.template_items(),
                    Popup::Versions => self.version_items(),
                    Popup::TrackPresets(id) => self.track_preset_items(*id),
                    Popup::Param(target) => self.param_items(target),
                    Popup::Channel(id) => self.channel_items(*id),
                    Popup::CutGroup(id) => self.cut_items(*id),
                    Popup::PlayAlso(id) => self.also_items(*id),
                    Popup::Outs(id) => self.outs_items(*id),
                    Popup::OutTo(id, pair) => self.out_items(*id, *pair),
                    Popup::Track(id) => self.track_items(*id, at),
                    Popup::Slot(id) => self.slot_items(*id),
                    Popup::Clip(id) => self.clip_items(*id),
                    Popup::Lane(id) => self.lane_items(*id),
                    Popup::AddToSong(place) => self.add_items(*place),
                    Popup::Pattern => self.pattern_items(),
                    Popup::AddRoute(id) => self.route_items(*id),
                    Popup::NoteTools => note_tool_items(at),
                    Popup::Progressions => progression_items(self.notes.root),
                    Popup::Tags(key, name) => self.tag_items(key, name),
                    Popup::NoteProperty(steps) => self.property_items(*steps),
                    Popup::Marker(tick) => self.marker_items(*tick),
                    Popup::Ruler(tick) => self.ruler_items(*tick),
                    Popup::Arrangement => self.arrangement_items(),
                    Popup::Fill(id) => self.fill_items(*id),
                    Popup::Group(id) => self.group_items(*id),
                    Popup::Presets(owner) => self.preset_items(*owner),
                    Popup::Patch => self.patch_items(),
                    Popup::TrackSource(id) => self.source_items(*id),
                    Popup::InsertEnd(id, is_send) => self.insert_items(*id, *is_send),
                    _ => Vec::new(),
                };
                let height = height_of(&items);
                width = width_of(&items);
                let list = scrollable(column(items.into_iter().map(item_view))).style(theme::scroll);
                (list.into(), height)
            }
        };
        let Size { width: wide, height: tall } = self.current_size();
        let height = height.min(tall - 16.0);
        let x = at.x.min(wide - width - 8.0).max(4.0);
        let y = at.y.min(tall - height - 8.0).max(4.0);
        let menu = container(content).width(width).height(height).padding(6).style(theme::popup);
        let close = mouse_area(container(space::horizontal()).width(Length::Fill).height(Length::Fill))
            .on_press(Message::ClosePopup)
            .on_right_press(Message::ClosePopup);
        stack![opaque(close), pin(opaque(menu)).x(x).y(y)].into()
    }
}
