use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use iced::widget::{button, column, container, row, scrollable, space, text_input};
use iced::{Alignment, Color, Element, Length};
use zest_host_ipc::CatalogEntry;
use zeststepper_audio::sample_file;
use zeststepper_dsp::{DEVICES, DeviceType};

use crate::app::App;
use crate::drag::{Load, grab};
use crate::icons::icon;
use crate::kit::{SMALL, TEXT, icon_button, label, press_at, small_icon};
use crate::message::{BrowserAct, DeviceChoice, Message, Popup, SongAct};
use crate::settings::{SOUND, Settings};
use crate::theme::{self, Look, colors};

pub const WIDTH: f32 = 264.0;
const INDEX_LIMIT: usize = 100_000;
const RESULTS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Samples,
    Instruments,
    Effects,
    Project,
}

#[derive(Debug, Clone)]
struct Entry {
    path: PathBuf,
    name: String,
    is_folder: bool,
}

pub struct Browser {
    pub tab: Tab,
    pub search: String,
    pub tag: Option<String>,
    pub chosen: Option<PathBuf>,
    roots: Vec<PathBuf>,
    open: HashSet<PathBuf>,
    listing: HashMap<PathBuf, Vec<Entry>>,
    index: Arc<RwLock<Vec<PathBuf>>>,
    pub open_groups: HashSet<String>,
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn list(folder: &Path) -> Vec<Entry> {
    let mut entries: Vec<Entry> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| !name_of(p).starts_with('.'))
        .map(|path| Entry { name: name_of(&path), is_folder: path.is_dir(), path })
        .filter(|e| e.is_folder || sample_file::is_sample(&e.path) || sample_file::is_font(&e.path))
        .collect();
    entries.sort_by_key(|e| (!e.is_folder, e.name.to_lowercase()));
    entries
}

fn build_index(roots: Vec<PathBuf>, index: Arc<RwLock<Vec<PathBuf>>>) {
    let mut waiting = roots;
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    while let Some(folder) = waiting.pop() {
        if found.len() >= INDEX_LIMIT || !seen.insert(folder.canonicalize().unwrap_or(folder.clone())) {
            continue;
        }
        for entry in list(&folder) {
            if entry.is_folder { waiting.push(entry.path) } else { found.push(entry.path) }
        }
    }
    if let Ok(mut index) = index.write() {
        *index = found;
    }
}

impl Browser {
    pub fn new(settings: &Settings) -> Self {
        let mut browser = Self {
            tab: Tab::Samples,
            search: String::new(),
            tag: None,
            chosen: None,
            roots: Vec::new(),
            open: HashSet::new(),
            listing: HashMap::new(),
            index: Arc::default(),
            open_groups: HashSet::from([ZESTKEYS.to_string()]),
        };
        browser.set_roots(&settings.sample_folders);
        browser
    }

    pub fn set_roots(&mut self, roots: &[PathBuf]) {
        self.roots = roots.to_vec();
        self.index = Arc::default();
        let (roots, index) = (self.roots.clone(), self.index.clone());
        std::thread::spawn(move || build_index(roots, index));
    }

    pub fn toggle(&mut self, path: PathBuf) {
        if !self.open.remove(&path) {
            self.listing.insert(path.clone(), list(&path));
            self.open.insert(path);
        }
    }

    fn rows(&self, tags: &BTreeMap<String, BTreeSet<String>>) -> Vec<(usize, Entry)> {
        let file = |path: &Path| (0, Entry { name: name_of(path), path: path.into(), is_folder: false });
        let words: Vec<String> = self.search.to_lowercase().split_whitespace().map(String::from).collect();
        let matches = |path: &Path| {
            let own = tags.get(&sound_key(path)).into_iter().flatten().map(String::as_str);
            let text = own.fold(path.to_string_lossy().to_lowercase(), |text, tag| text + " " + tag);
            words.iter().all(|w| text.contains(w))
        };
        if let Some(tag) = &self.tag {
            let sounds = tags.iter().filter(|(_, own)| own.contains(tag)).filter_map(|(key, _)| key.strip_prefix(SOUND));
            return sounds.map(Path::new).filter(|p| matches(p)).map(file).collect();
        }
        if !words.is_empty() {
            let Ok(index) = self.index.read() else { return Vec::new() };
            return index.iter().filter(|p| matches(p)).take(RESULTS).map(|p| file(p)).collect();
        }
        let mut rows = Vec::new();
        for root in &self.roots {
            rows.push((0, Entry { path: root.clone(), name: name_of(root), is_folder: true }));
            self.push_children(root, 1, &mut rows);
        }
        rows
    }

    fn push_children(&self, folder: &Path, depth: usize, rows: &mut Vec<(usize, Entry)>) {
        if !self.open.contains(folder) {
            return;
        }
        for entry in self.listing.get(folder).into_iter().flatten() {
            rows.push((depth, entry.clone()));
            if entry.is_folder {
                self.push_children(&entry.path, depth + 1, rows);
            }
        }
    }
}

pub fn is_effect(entry: &CatalogEntry) -> bool {
    entry.audio_outputs > 0 && entry.audio_inputs > 0 && !entry.is_instrument()
}

#[derive(Debug, Clone)]
pub struct Listed {
    pub choice: DeviceChoice,
    pub name: String,
    pub detail: String,
    pub group: String,
    pub is_instrument: bool,
    pub is_built_in: bool,
    text: String,
}

pub struct Group<'a> {
    pub name: &'a str,
    pub is_open: bool,
    pub count: usize,
    pub devices: Vec<&'a Listed>,
}

fn author_name(text: &str) -> &str {
    let end = text.find(['<', '(']).filter(|at| *at > 0).unwrap_or(text.len());
    text[..end].trim().trim_end_matches(',')
}

const ZESTKEYS: &str = "ZestKeys";

pub fn list_devices(catalog: &[CatalogEntry]) -> Vec<Listed> {
    let listed = |choice, name: &str, detail: String, group: String, is_instrument| Listed {
        choice,
        text: format!("{group} {name} {detail}").to_lowercase(),
        name: name.into(),
        detail,
        group,
        is_instrument,
        is_built_in: false,
    };
    let built_in = DEVICES.iter().map(|d| {
        let is_instrument = d.kind == DeviceType::Instrument;
        let device = listed(DeviceChoice::BuiltIn(d.id), d.name, String::new(), d.group.into(), is_instrument);
        Listed { is_built_in: true, ..device }
    });
    let patches = [(true, "Instruments"), (false, "Utility")].map(|(is_instrument, group)| {
        let device = listed(DeviceChoice::Patch(is_instrument), "Patch", String::new(), group.into(), is_instrument);
        Listed { is_built_in: true, ..device }
    });
    let pads = Listed { is_built_in: true, ..listed(DeviceChoice::Pads, "Drum Pads", String::new(), "Instruments".into(), true) };
    let patches = std::iter::once(pads).chain(patches);
    let mut plugins: Vec<_> = catalog
        .iter()
        .filter(|e| e.is_instrument() || is_effect(e))
        .map(|e| {
            let author = e.author.as_deref().map(author_name).filter(|a| !a.is_empty());
            let group = if zeststepper_link::is_zestkeys(e) { ZESTKEYS } else { author.unwrap_or("Other plugins") };
            listed(DeviceChoice::Plugin(e.key.clone()), &e.name, e.key.format.to_uppercase(), group.into(), e.is_instrument())
        })
        .collect();
    plugins.sort_by_cached_key(|e| (e.group != ZESTKEYS, e.group.to_lowercase(), e.name.to_lowercase()));
    built_in.chain(patches).chain(plugins).collect()
}

pub fn device_groups<'a>(
    devices: &'a [Listed],
    open: &HashSet<String>,
    instruments: bool,
    search: &str,
    limit: usize,
) -> Vec<Group<'a>> {
    let search = search.to_lowercase();
    let words: Vec<&str> = search.split_whitespace().collect();
    let mut groups: Vec<Group> = Vec::new();
    let mut shown = 0;
    for device in devices.iter().filter(|d| d.is_instrument == instruments) {
        if !words.iter().all(|w| device.text.contains(w)) {
            continue;
        }
        if groups.last().is_none_or(|g| g.name.to_lowercase() != device.group.to_lowercase()) {
            let is_open = !words.is_empty() || device.is_built_in || open.contains(&device.group);
            groups.push(Group { name: &device.group, is_open, count: 0, devices: Vec::new() });
        }
        if let Some(group) = groups.last_mut() {
            group.count += 1;
            if group.is_open && shown < limit {
                group.devices.push(device);
                shown += 1;
            }
        }
    }
    groups
}

pub fn sound_key(path: &Path) -> String {
    format!("{SOUND}{}", path.display())
}

pub fn device_key(choice: &DeviceChoice) -> String {
    match choice {
        DeviceChoice::BuiltIn(id) => format!("device:{id}"),
        DeviceChoice::Patch(plays) => format!("patch:{plays}"),
        DeviceChoice::Pads => "pads".into(),
        DeviceChoice::Plugin(key) => format!("plugin:{}:{}", key.format, key.uri),
    }
}

fn heading<'a>(name: impl iced::widget::text::IntoFragment<'a>) -> Element<'a, Message> {
    container(label(name, SMALL, colors().muted)).padding([6, 6]).into()
}

pub fn row_button<'a>(
    icon_name: &str,
    tint: Color,
    name: impl iced::widget::text::IntoFragment<'a>,
    detail: String,
    chosen: bool,
    message: Message,
) -> Element<'a, Message> {
    let c = colors();
    let content = row![
        icon(icon_name, 13.0, tint),
        container(label(name, TEXT, c.text).wrapping(iced::widget::text::Wrapping::None)).clip(true).width(Length::Fill),
        label(detail, 10.0, c.faint),
    ]
    .spacing(7)
    .align_y(Alignment::Center);
    button(container(content).clip(true).width(Length::Fill))
        .padding([4, 6])
        .width(Length::Fill)
        .style(theme::button_style(if chosen { Look::On } else { Look::Row }))
        .on_press(message)
        .into()
}

fn tagged<'a>(body: Element<'a, Message>, key: String, name: String) -> Element<'a, Message> {
    press_at(body).right(move |at| Message::OpenPopup(Popup::Tags(key.clone(), name.clone()), at)).into()
}

impl App {
    pub fn browser_view(&self) -> Element<'_, Message> {
        let c = colors();
        let b = &self.browser;
        let act = Message::Browser;
        let tab = |name: &str, hint: &str, tab: Tab| {
            icon_button(name, hint, if b.tab == tab { Look::On } else { Look::Plain }, Some(act(BrowserAct::Tab(tab))))
        };
        let extra: Element<Message> = match b.tab {
            Tab::Samples => icon_button("plus", "Add a sample folder", Look::Plain, Some(act(BrowserAct::AddFolder))),
            Tab::Instruments | Tab::Effects => {
                let message = self.scan.is_none().then_some(act(BrowserAct::Rescan));
                icon_button("refresh", "Look for plugins again", Look::Plain, message)
            }
            Tab::Project => space::horizontal().width(0).into(),
        };
        let tabs = row![
            tab("folder", "Samples", Tab::Samples),
            tab("piano", "Instruments", Tab::Instruments),
            tab("knob", "Effects", Tab::Effects),
            tab("song", "Patterns, sounds and automation of this project", Tab::Project),
            space::horizontal(),
            extra,
        ]
        .spacing(4);
        let search = text_input("Search", &b.search)
            .on_input(move |text| act(BrowserAct::Search(text)))
            .size(TEXT)
            .padding([5, 8])
            .style(theme::input);
        let list: Element<Message> = match b.tab {
            Tab::Samples => self.sample_rows(),
            Tab::Instruments => self.device_rows(true),
            Tab::Effects => self.device_rows(false),
            Tab::Project => self.project_rows(),
        };
        let mut content = column![tabs, search].spacing(8).padding(iced::Padding { top: 8.0, right: 8.0, bottom: 0.0, left: 8.0 });
        if let Some((done, total)) = self.scan_progress {
            let text = if total > 0 { format!("Looking for plugins, {done} of {total}") } else { "Looking for plugins".into() };
            content = content.push(label(text, SMALL, c.accent));
        }
        let list = scrollable(container(list).padding(iced::Padding { right: 10.0, bottom: 8.0, ..Default::default() }))
            .style(theme::scroll)
            .width(Length::Fill)
            .height(Length::Fill);
        if let Some(tags) = self.tag_row() {
            content = content.push(tags);
        }
        content = content.push(list);
        container(content).width(WIDTH).height(Length::Fill).style(theme::panel).into()
    }

    fn tag_row(&self) -> Option<Element<'_, Message>> {
        let b = &self.browser;
        let known = match b.tab {
            Tab::Samples => self.settings.known_tags(true),
            Tab::Instruments | Tab::Effects => self.settings.known_tags(false),
            Tab::Project => return None,
        };
        let chip = |tag: &str| {
            let on = b.tag.as_deref() == Some(tag);
            let to = (!on).then(|| tag.to_string());
            button(label(tag.to_string(), SMALL, colors().text))
                .padding([2, 8])
                .style(theme::button_style(if on { Look::On } else { Look::Raised }))
                .on_press(Message::Browser(BrowserAct::ShowTag(to)))
                .into()
        };
        (!known.is_empty()).then(|| row(known.into_iter().map(chip)).spacing(4).wrap().vertical_spacing(4).into())
    }

    fn sample_rows(&self) -> Element<'_, Message> {
        let c = colors();
        let b = &self.browser;
        let rows = b.rows(&self.settings.tags);
        if rows.is_empty() {
            let text = if b.search.is_empty() { "Add a folder with samples, or drop files on the window." } else { "Nothing found" };
            return container(label(text, TEXT, c.muted)).padding(8).into();
        }
        let plain = b.search.trim().is_empty() && b.tag.is_none();
        let kept = self.settings.favourites.iter().filter(|_| plain).filter_map(|key| {
            let path = PathBuf::from(key.strip_prefix(SOUND)?);
            Some((0, Entry { name: name_of(&path), path, is_folder: false }))
        });
        let kept: Vec<_> = kept.collect();
        let has_kept = !kept.is_empty();
        let line = |(depth, entry): (usize, Entry)| {
            let indent = space::horizontal().width(depth as f32 * 12.0);
            if entry.is_folder {
                let open = b.open.contains(&entry.path);
                let message = Message::Browser(BrowserAct::Toggle(entry.path.clone()));
                let body = row_button(if open { "down" } else { "folder" }, c.muted, entry.name, String::new(), false, message);
                let mut line = row![indent, body].align_y(Alignment::Center);
                if depth == 0 {
                    let remove = Message::Browser(BrowserAct::RemoveFolder(entry.path));
                    line = line.push(small_icon("close", "Take this folder off the list", Look::Plain, Some(remove)));
                }
                return line.into();
            }
            let chosen = b.chosen.as_ref() == Some(&entry.path);
            let is_font = sample_file::is_font(&entry.path);
            let preview = Message::Browser(BrowserAct::Preview(entry.path.clone()));
            let body = row_button(if is_font { "piano" } else { "wave" }, c.audio, entry.name.clone(), String::new(), chosen, preview);
            let twice = Message::Browser(BrowserAct::AddSample(entry.path.clone()));
            let name = entry.name.clone();
            let body = grab(body, Load::Sound(entry.path.clone()), entry.name, Some(twice));
            let body = tagged(body, sound_key(&entry.path), name);
            let mut lines = column![row![indent, body, self.star(sound_key(&entry.path))].align_y(Alignment::Center)];
            if chosen {
                let to = |name: &str, hint: &str, act: BrowserAct| small_icon(name, hint, Look::Raised, Some(Message::Browser(act)));
                let fits = self.settings.previews_in_tempo;
                let sounds = (!is_font).then(|| {
                    let look = if fits { Look::On } else { Look::Raised };
                    let hint = "Listen to loops at the tempo of the song";
                    row![
                        small_icon("metronome", hint, look, Some(Message::Browser(BrowserAct::InTempo))),
                        to("song", "Place in the song", BrowserAct::PlaceSample(entry.path.clone())),
                        to("stop", "Stop listening", BrowserAct::StopPreview),
                    ]
                    .spacing(4)
                });
                lines = lines.push(
                    row![
                        space::horizontal(),
                        to("steps", "Add as a channel", BrowserAct::AddSample(entry.path.clone())),
                        to("refresh", "Use in the selected channel", BrowserAct::ReplaceSample(entry.path)),
                        sounds,
                    ]
                    .spacing(4)
                    .padding([2, 4]),
                );
            }
            lines.into()
        };
        let mut list = column![];
        if has_kept {
            list = list.push(heading("Favourites")).extend(kept.into_iter().map(line)).push(heading("Folders"));
        }
        list.extend(rows.into_iter().map(line)).into()
    }

    fn star(&self, key: String) -> Element<'_, Message> {
        let on = self.settings.favourites.contains(&key);
        let hint = if on { "Take off the favourites" } else { "Add to the favourites" };
        let color = if on { colors().accent } else { colors().line };
        let act = Message::Browser(BrowserAct::Favourite(key));
        crate::kit::tip(button(icon("star", 11.0, color)).padding(4).style(theme::button_style(Look::Plain)).on_press(act), hint)
    }

    fn device_row<'a>(&'a self, device: &'a Listed) -> Element<'a, Message> {
        let c = colors();
        let choice = device.choice.clone();
        let act = if device.is_instrument { BrowserAct::AddInstrument(choice) } else { BrowserAct::AddEffect(choice) };
        let (symbol, tint) = match (device.is_built_in, device.is_instrument) {
            (false, _) => ("plug", c.midi),
            (_, true) => ("piano", c.accent),
            _ => ("knob", c.accent),
        };
        let load = Load::Device(device.choice.clone(), device.is_instrument);
        let body = row_button(symbol, tint, &device.name, device.detail.clone(), false, Message::Browser(act));
        let body = tagged(grab(body, load, device.name.clone(), None), device_key(&device.choice), device.name.clone());
        row![body, self.star(device_key(&device.choice))].align_y(Alignment::Center).into()
    }

    fn device_rows(&self, instruments: bool) -> Element<'_, Message> {
        let c = colors();
        let mut list = column![];
        let b = &self.browser;
        if let Some(tag) = &b.tag {
            let search = b.search.to_lowercase();
            let wanted = |d: &&Listed| d.is_instrument == instruments && self.settings.is_tagged(&device_key(&d.choice), tag);
            let found = self.devices.iter().filter(wanted).filter(|d| search.split_whitespace().all(|w| d.text.contains(w)));
            return list.extend(found.map(|d| self.device_row(d))).into();
        }
        let groups = device_groups(&self.devices, &b.open_groups, instruments, &b.search, RESULTS);
        if groups.is_empty() {
            return container(label("Nothing found", TEXT, c.muted)).padding(8).into();
        }
        let is_kept = |d: &&Listed| d.is_instrument == instruments && self.settings.favourites.contains(&device_key(&d.choice));
        let kept: Vec<&Listed> = self.devices.iter().filter(|_| b.search.trim().is_empty()).filter(is_kept).collect();
        if !kept.is_empty() {
            list = list.push(heading("Favourites")).extend(kept.into_iter().map(|d| self.device_row(d)));
        }
        for group in groups {
            let first_built_in = group.devices.first().is_some_and(|d| d.is_built_in);
            if first_built_in || !b.search.trim().is_empty() {
                list = list.push(heading(group.name));
            } else {
                let symbol = if group.is_open { "down" } else { "right" };
                let toggle = Message::Browser(BrowserAct::ToggleGroup(group.name.to_string()));
                list = list.push(row_button(symbol, c.muted, group.name, group.count.to_string(), false, toggle));
            }
            list = list.extend(group.devices.into_iter().map(|d| self.device_row(d)));
        }
        if !instruments {
            let name = self.project().track(self.track).map_or("", |t| t.name.as_str());
            list = list.push(heading(format!("Effects are added to: {name}")));
        }
        list.into()
    }

    fn project_rows(&self) -> Element<'_, Message> {
        let search = self.browser.search.to_lowercase();
        let rows = self.brushes().into_iter().filter(|b| b.1.to_lowercase().contains(&search)).map(|brush| {
            let symbol = match brush.0 {
                zeststepper_model::ClipSource::Pattern(_) => "steps",
                zeststepper_model::ClipSource::Audio { .. } => "wave",
                zeststepper_model::ClipSource::Automation(_) => "curve",
            };
            let tint = self.source_name(brush.0).1;
            let body = row_button(symbol, tint, brush.1.clone(), String::new(), self.song.brush == brush.0, Message::Song(SongAct::Brush(brush.0)));
            let body = grab(body, Load::Clip(brush.0), brush.1, None);
            match brush.0 {
                zeststepper_model::ClipSource::Pattern(id) => press_at(body).right(move |at| Message::PatternMenu(id, at)).into(),
                _ => body,
            }
        });
        let new = row_button("plus", colors().muted, "New pattern", "F4".into(), false, Message::NamePattern);
        let hint = label("Choose what the pencil places in the song.", SMALL, colors().muted);
        column![container(hint).padding(6), new, column(rows)].into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_groups_stay_closed_until_they_are_opened_or_searched() {
        let entry = |name: &str, author: &str, inputs: usize| CatalogEntry {
            key: zest_host_ipc::PluginKey { format: "CLAP".into(), uri: name.into() },
            name: name.into(),
            author: Some(author.into()),
            category: if inputs == 0 { "Instrument".into() } else { String::new() },
            audio_inputs: inputs,
            audio_outputs: 2,
            midi_input: false,
            has_ui: true,
            library_path: String::new(),
            info: serde_json::Value::Null,
        };
        let devices = list_devices(&[entry("Zoom", "B", 2), entry("Echo", "a", 2), entry("Keys", "B", 0), entry("Room", "B", 2)]);
        let names = |instruments: bool, open: &[&str], search: &str| -> Vec<String> {
            let open = open.iter().map(|s| s.to_string()).collect();
            let groups = device_groups(&devices, &open, instruments, search, 100);
            groups.iter().flat_map(|g| &g.devices).filter(|d| !d.is_built_in).map(|d| d.name.clone()).collect()
        };
        assert!(names(false, &[], "").is_empty());
        assert_eq!(names(false, &["B"], ""), ["Room", "Zoom"]);
        assert_eq!(names(false, &[], "clap"), ["Echo", "Room", "Zoom"]);
        assert_eq!(names(true, &["B"], ""), ["Keys"]);
        assert_eq!(author_name("A Person <a at b dot c>"), "A Person");
        assert_eq!(author_name("<unknown>"), "<unknown>");
    }

    #[test]
    fn folders_open_and_search_finds_files_below_them() {
        let root = std::env::temp_dir().join(format!("zeststepper-browser-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Drums/Kicks")).unwrap();
        for name in ["Drums/Kicks/Deep kick.wav", "Drums/snare.flac", "Drums/notes.txt", "Drums/.hidden.wav"] {
            std::fs::write(root.join(name), b"").unwrap();
        }
        let mut b = Browser::new(&Settings { sample_folders: vec![root.clone()], ..Settings::default() });
        let mut settings = Settings::default();
        assert_eq!(b.rows(&settings.tags).len(), 1);
        b.toggle(root.clone());
        b.toggle(root.join("Drums"));
        let names: Vec<_> = b.rows(&settings.tags).into_iter().map(|r| (r.0, r.1.name)).collect();
        assert_eq!(names[1..], [(1, "Drums".into()), (2, "Kicks".into()), (2, "snare.flac".into())]);
        build_index(vec![root.clone()], b.index.clone());
        b.search = "kick deep".into();
        assert_eq!(b.rows(&settings.tags).len(), 1);
        let snare = sound_key(&root.join("Drums/snare.flac"));
        settings.toggle_tag(&snare, "short");
        settings.toggle_tag("device:synth", "bass");
        assert_eq!(settings.known_tags(true).into_iter().collect::<Vec<_>>(), ["short"]);
        b.search = "short drums".into();
        assert_eq!(b.rows(&settings.tags)[0].1.name, "snare.flac", "a search looks at tags too");
        (b.search, b.tag) = (String::new(), Some("short".into()));
        assert_eq!(b.rows(&settings.tags).len(), 1);
        settings.toggle_tag(&snare, "short");
        assert!(b.rows(&settings.tags).is_empty() && settings.tags.len() == 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}
