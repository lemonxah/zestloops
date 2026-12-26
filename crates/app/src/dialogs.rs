use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use iced::widget::{checkbox, column, container, progress_bar, row, scrollable, slider, space, text_input};
use iced::{Alignment, Element, Length};
use zeststepper_audio::Route;
use zeststepper_audio::Format;
use zeststepper_engine::shared::AtomicF32;
use zeststepper_model::ParamTarget;

use crate::app::App;
use crate::device_view::Named;
use crate::icons::icon;
use crate::keys::{COMMANDS, Command, HINTS};
use crate::kit::{SMALL, TEXT, choose, label, small_icon, text_button};
use crate::formula::Draft;
use crate::message::{After, ExportAct, Level, Message, Naming, SettingsAct, What};
use crate::theme::{self, Look, colors};

#[derive(Debug, Clone)]
pub struct Job {
    pub progress: Arc<AtomicF32>,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Debug, Clone)]
pub struct ExportForm {
    pub what: What,
    pub format: Format,
    pub level: Level,
    pub rate: u32,
    pub stems: bool,
    pub job: Option<Job>,
}

#[derive(Debug, Clone)]
pub enum Dialog {
    Rename { what: Naming, text: String },
    Value { target: ParamTarget, text: String },
    Unsaved(After),
    Export(ExportForm),
    Settings,
    Keys,
    Midi,
    Sound,
    Script,
    Formula(Draft),
    BaySession(String),
}

pub const INPUT_ID: &str = "dialog-input";

fn tick_box<'a>(on: bool, content: &'a str, message: impl Fn(bool) -> Message + 'a) -> Element<'a, Message> {
    checkbox(on).label(content).on_toggle(message).size(16).text_size(TEXT).spacing(8).into()
}

fn field<'a>(name: &'a str, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    row![container(label(name, TEXT, colors().soft)).width(130), content.into()]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
}

pub fn frame<'a>(title: String, width: f32, body: Element<'a, Message>, buttons: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let c = colors();
    let head = row![label(title, 16.0, c.text), space::horizontal(), small_icon("close", "Close", Look::Plain, Some(Message::CloseDialog))]
        .align_y(Alignment::Center);
    let mut content = column![head, body].spacing(16);
    if !buttons.is_empty() {
        content = content.push(row![space::horizontal(), row(buttons).spacing(8)]);
    }
    container(content.padding(20)).width(width).style(theme::popup).into()
}

#[derive(Debug, Clone, PartialEq)]
struct RouteName(Route);

impl std::fmt::Display for RouteName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match &self.0 {
            Route::System => "System default",
            Route::Manual => "Do not connect",
            Route::Named(name) => name,
        })
    }
}

fn route_names(devices: &[String], chosen: &Route) -> Vec<RouteName> {
    let mut names = vec![RouteName(Route::System), RouteName(Route::Manual)];
    names.extend(devices.iter().map(|name| RouteName(Route::Named(name.clone()))));
    let chosen = RouteName(chosen.clone());
    if !names.contains(&chosen) {
        names.push(chosen);
    }
    names
}

impl App {
    pub fn dialog_view<'a>(&'a self, dialog: &'a Dialog) -> Element<'a, Message> {
        let c = colors();
        let input = |text: &'a str, hint: &'a str| {
            text_input(hint, text)
                .id(INPUT_ID)
                .on_input(Message::Text)
                .on_submit(Message::Submit)
                .size(TEXT)
                .padding(8)
                .style(theme::input)
        };
        match dialog {
            Dialog::Sound => match &self.editor {
                Some(editor) => self.editor_view(editor),
                None => space::horizontal().into(),
            },
            Dialog::Script => match &self.desk {
                Some(desk) => self.script_view(desk),
                None => space::horizontal().into(),
            },
            Dialog::Formula(draft) => self.formula_view(draft),
            Dialog::Rename { what, text } => {
                let (title, button, hint) = match what {
                    Naming::Pattern(_) => ("Name and colour of the pattern", "Done", "Name"),
                    Naming::Transpose(_) => ("Transpose the pattern", "Transpose", "Semitones"),
                    Naming::Preset(_) | Naming::TrackPreset(_) | Naming::Template => ("Save as", "Save", "Name"),
                    Naming::Tag(_) => ("New tag", "Add", "Name"),
                    Naming::Group(_) => ("Group", "Done", "Name"),
                    _ => ("Rename", "Rename", "Name"),
                };
                let mut body = column![input(text, hint)].spacing(12);
                if let Some(color) = self.color_of(what) {
                    body = body.push(crate::popups::swatches(what, color));
                }
                if let Naming::Transpose(_) = what {
                    body = body.push(label("Semitones, for example 12 or -5. Plain steps keep their pitch.", SMALL, c.muted));
                }
                frame(
                    title.into(),
                    360.0,
                    body.into(),
                    vec![
                        text_button("Cancel", Look::Raised, Some(Message::CloseDialog)),
                        text_button(button, Look::Accent, Some(Message::Submit)),
                    ],
                )
            }
            Dialog::Value { target, text } => {
                let param = crate::params::get(self.project(), &self.controller.plugins, target);
                let title = param.map_or_else(|| "Value".into(), |p| p.name);
                frame(
                    title,
                    320.0,
                    input(text, "Value").into(),
                    vec![
                        text_button("Cancel", Look::Raised, Some(Message::CloseDialog)),
                        text_button("Set", Look::Accent, Some(Message::Submit)),
                    ],
                )
            }
            Dialog::Unsaved(after) => frame(
                format!("Save changes to {}?", self.project_name()),
                440.0,
                label("The project has changes that are not saved.", TEXT, c.soft).into(),
                vec![
                    text_button("Cancel", Look::Raised, Some(Message::CloseDialog)),
                    text_button("Discard changes", Look::Danger, Some(Message::Discard(after.clone()))),
                    text_button("Save", Look::Accent, Some(Message::SaveThen(after.clone()))),
                ],
            ),
            Dialog::BaySession(name) => frame(
                format!("Switch ZestBay to the session {name}?"),
                440.0,
                label("This project was set up with that session. ZestBay has another one open.", TEXT, c.soft).into(),
                vec![
                    text_button("Leave ZestBay as it is", Look::Raised, Some(Message::CloseDialog)),
                    text_button("Switch", Look::Accent, Some(Message::SwitchBay(name.clone()))),
                ],
            ),
            Dialog::Export(form) => self.export_view(form),
            Dialog::Settings => self.settings_view(),
            Dialog::Keys => {
                let line = |command: &'static Command| {
                    let waits = self.choosing_keys == Some(command.id);
                    let text = if waits { "Press the keys".to_string() } else { self.keys_of(command).join("  or  ") };
                    let look = if waits { Look::On } else { Look::Raised };
                    let changed = self.settings.keys.contains_key(command.id);
                    let mut line = row![
                        container(label(command.name, TEXT, c.soft)).width(Length::Fill),
                        text_button(if text.is_empty() { "None".into() } else { text }, look, Some(Message::ChooseKeys(Some(command.id)))),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center);
                    if changed {
                        line = line.push(small_icon("undo", "Use the keys it came with", Look::Plain, Some(Message::ResetKeys(command.id))));
                    }
                    line.into()
                };
                let commands = column(COMMANDS.iter().map(line)).spacing(5);
                let rows = HINTS.iter().map(|(keys, what)| {
                    row![container(label(*keys, TEXT, c.text)).width(240), label(*what, TEXT, c.soft)].spacing(10).into()
                });
                let hints = column![label("Mouse", TEXT, c.text), column(rows).spacing(8)].spacing(10);
                let list = scrollable(column![commands, hints].spacing(18).padding([0, 14])).style(theme::scroll).height(Length::Shrink);
                frame("Keys".into(), 640.0, container(list).max_height(560).into(), vec![])
            }
            Dialog::Midi => {
                let line = |(id, name): &'static (&'static str, &'static str)| {
                    let link = self.settings.links.iter().find(|l| l.to == *id);
                    let waits = matches!(&self.learning, Some(crate::app::Learning::Global(to)) if to == id);
                    let text = match link {
                        _ if waits => "Move a knob or key".to_string(),
                        Some(link) => format!("Control {} on channel {}", link.controller, link.channel + 1),
                        None => "Not linked".into(),
                    };
                    row![
                        container(label(*name, TEXT, c.soft)).width(Length::Fill),
                        text_button(text, if waits { Look::On } else { Look::Raised }, Some(Message::LearnGlobal(Some(id)))),
                        small_icon("close", "Remove the link", Look::Plain, link.map(|_| Message::UnlinkGlobal(id))),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .into()
                };
                let hint = "These links work in every project. To link one knob of a project, right-click that knob.";
                let list = scrollable(column(crate::motion::GLOBALS.iter().map(line)).spacing(5).padding([0, 14])).style(theme::scroll);
                let body = column![self.surface_part(), label(hint, SMALL, c.muted), container(list).max_height(380)].spacing(12);
                frame("MIDI controls".into(), 600.0, body.into(), vec![text_button("Done", Look::Accent, Some(Message::CloseDialog))])
            }
        }
    }

    fn surface_part(&self) -> Element<'_, Message> {
        let c = colors();
        let act = Message::Settings;
        let now = &self.settings.controller_script;
        let own = self.own_controllers();
        let supplied = crate::surface::BUILT_IN.iter().map(|b| b.0.to_string()).filter(|name| !own.contains(name));
        let mut scripts = vec![Named(String::new(), "No script".to_string())];
        scripts.extend(supplied.chain(own.clone()).map(|name| Named(name.clone(), name)));
        let script = scripts.iter().find(|s| s.0 == *now).cloned();
        let short = |port: &String| port.split_once(':').map_or(port.clone(), |p| p.1.trim().to_string());
        let mut ports = vec![Named(None, "Connect it by hand".to_string())];
        ports.extend(self.controller_names.iter().map(|port| Named(Some(port.clone()), short(port))));
        let chosen = &self.settings.controller_port;
        if let Some(port) = chosen.as_ref().filter(|p| !self.controller_names.contains(p)) {
            ports.push(Named(Some(port.clone()), format!("{} (missing)", short(port))));
        }
        let port = ports.iter().find(|p| p.0 == *chosen).cloned();
        let again = (!now.is_empty()).then(|| act(SettingsAct::ControllerScript(now.clone())));
        let state = match &self.surface {
            Some(script) => match (&script.error, script.printed.borrow().trim_end()) {
                (Some(error), _) => label(error.clone(), SMALL, c.danger),
                (None, "") => label("The script runs. It uses the ports control_in and control_out", SMALL, c.muted),
                (None, text) => label(text.to_string(), SMALL, c.text),
            },
            None => label(format!("Own scripts are read from {}", self.controllers_folder().display()), SMALL, c.muted),
        };
        let scripts = row![
            choose(scripts, script, 240, move |s| act(SettingsAct::ControllerScript(s.0))),
            small_icon("refresh", "Read the script again", Look::Plain, again),
        ];
        column![
            field("Controller script", scripts.spacing(6).align_y(Alignment::Center)),
            field("Controller", choose(ports, port, 320, move |p| act(SettingsAct::ControllerPort(p.0)))),
            state,
        ]
        .spacing(8)
        .into()
    }

    fn export_view<'a>(&'a self, form: &'a ExportForm) -> Element<'a, Message> {
        let c = colors();
        if let Some(job) = &form.job {
            let body = column![
                label("Writing the file", TEXT, c.soft),
                progress_bar(0.0..=1.0, job.progress.load()).girth(8.0),
            ]
            .spacing(10);
            let stopping = job.cancel.load(Ordering::Relaxed);
            let cancel = (!stopping).then_some(Message::Export(ExportAct::Cancel));
            return frame("Export".into(), 420.0, body.into(), vec![text_button("Cancel", Look::Raised, cancel)]);
        }
        let act = Message::Export;
        let mut parts = vec![Named(What::Song, "Whole song".to_string())];
        if self.project().loop_region.is_some() {
            parts.push(Named(What::Loop, "The looped part".to_string()));
        }
        parts.push(Named(What::Pattern, format!("Pattern: {}", self.current_pattern().name)));
        let selected = parts.iter().find(|p| p.0 == form.what).cloned();
        let body = column![
            field("Export", choose(parts, selected, 240, move |p| act(ExportAct::What(p.0)))),
            field("Format", choose(Format::available(), Some(form.format), 240, move |f| act(ExportAct::Format(f)))),
            field("Loudness", choose(Level::ALL.to_vec(), Some(form.level), 240, move |l| act(ExportAct::Level(l)))),
            field(
                "Sample rate",
                choose(vec![44_100u32, 48_000, 88_200, 96_000], Some(form.rate), 240, move |r| act(ExportAct::Rate(r))),
            ),
            field("", tick_box(form.stems, "Also write every mixer track to its own file", move |on| act(ExportAct::Stems(on)))),
        ]
        .push(crate::insert_view::has_inserts(self.project()).then(|| {
            label("External inserts are left out. Record their sound to a track to keep it.", SMALL, colors().warm)
        }))
        .spacing(12);
        frame(
            "Export sound".into(),
            460.0,
            body.into(),
            vec![
                text_button("Cancel", Look::Raised, Some(Message::CloseDialog)),
                text_button("Export", Look::Accent, Some(act(ExportAct::Start))),
            ],
        )
    }

    fn shared_folders(&self) -> Element<'_, Message> {
        let shared = zeststepper_link::bay_plugin_folders(&self.bay_files());
        let folders: std::collections::BTreeSet<_> = shared.into_values().flatten().collect();
        let line = |f: std::path::PathBuf| label(format!("{} (from ZestBay)", f.display()), SMALL, colors().muted).into();
        column(folders.into_iter().map(line)).spacing(4).into()
    }

    fn settings_view(&self) -> Element<'_, Message> {
        let c = colors();
        let s = &self.settings;
        let act = Message::Settings;
        let folder = |path: &std::path::PathBuf, message: Message| {
            row![
                icon("folder", 14.0, c.muted),
                label(path.display().to_string(), TEXT, c.text).width(Length::Fill),
                small_icon("close", "Remove", Look::Plain, Some(message)),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
        };
        let plugins = s.plugin_folders.iter().map(|p| folder(p, act(SettingsAct::RemovePluginFolder(p.clone()))));
        let zestbay = if self.bay_running { "ZestBay is running" } else { "ZestBay is not running" };
        let sound: Element<Message> = if self.device.is_real() {
            let quality = format!("{:.0} Hz, {} frames", self.info.rate, self.info.frames);
            label(if self.info.connected { quality } else { format!("{quality}, not connected") }, SMALL, c.muted).into()
        } else {
            row![
                label("There is no sound server", TEXT, c.warm),
                text_button("Try again", Look::Raised, Some(act(SettingsAct::Reconnect))),
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .into()
        };
        let (outputs, inputs) = (route_names(&self.sound_names.0, &s.output), route_names(&self.sound_names.1, &s.input));
        let body = column![
            field("Colours", choose(theme::names(), Some(s.palette.clone()), 220, move |n| act(SettingsAct::Palette(n)))),
            field(
                "Size",
                row![
                    slider(0.7..=2.0, s.scale, move |v| act(SettingsAct::Scale(v))).step(0.05f32).width(220),
                    label(format!("{:.0}%", s.scale * 100.0), TEXT, c.soft),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ),
            field(
                "Sound output",
                column![
                    choose(outputs, Some(RouteName(s.output.clone())), 320, move |r| act(SettingsAct::Output(r.0))),
                    sound,
                ]
                .spacing(6),
            ),
            field(
                "Sound input",
                column![
                    choose(inputs, Some(RouteName(s.input.clone())), 320, move |r| act(SettingsAct::Input(r.0))),
                    label("Connected while the microphone button is on", SMALL, c.muted),
                ]
                .spacing(6),
            ),
            field(
                "MIDI",
                row![
                    tick_box(s.hears_keyboards, "Connect every MIDI keyboard", move |on| act(SettingsAct::Keyboards(on))),
                    space::horizontal(),
                    text_button("MIDI controls", Look::Raised, Some(Message::ShowMidi)),
                ]
                .align_y(Alignment::Center),
            ),
            field(
                "Recording",
                column![
                    tick_box(s.count_in, "Count one bar before recording", move |on| act(SettingsAct::CountIn(on))),
                    tick_box(s.replaces, "Replace the old notes of the channel", move |on| act(SettingsAct::Replaces(on))),
                    tick_box(s.punches, "Record sound only inside the loop", move |on| act(SettingsAct::Punches(on))),
                ]
                .spacing(6),
            ),
            field("Processor", tick_box(!s.one_core, "Work on several cores when the project is heavy", move |on| act(SettingsAct::Cores(on)))),
            field("Keyboard", tick_box(s.type_notes, "Play notes with the typing keyboard", move |on| act(SettingsAct::TypeNotes(on)))),
            field(
                "Transport",
                tick_box(s.shares_transport, "Start, stop and keep time with other programs", move |on| act(SettingsAct::Transport(on))),
            ),
            field(
                "ZestBay",
                column![
                    tick_box(s.leads_zestbay, "Send tempo and time signature to ZestBay", move |on| act(SettingsAct::LeadZestBay(on))),
                    label(zestbay, SMALL, c.muted),
                ]
                .spacing(6),
            ),
            field(
                "Plugin folders",
                column![
                    column(plugins).spacing(4),
                    self.shared_folders(),
                    text_button("Add folder", Look::Raised, Some(act(SettingsAct::AddPluginFolder))),
                ]
                .spacing(6),
            ),
        ]
        .spacing(14);
        frame("Settings".into(), 620.0, body.into(), vec![text_button("Done", Look::Accent, Some(Message::CloseDialog))])
    }
}
