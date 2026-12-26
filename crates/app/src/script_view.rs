use std::collections::BTreeMap;
use std::path::PathBuf;

use iced::widget::{button, column, container, mouse_area, row, scrollable, slider, space, text_editor, text_input};
use iced::{Alignment, Element, Font, Length, Task};
use zeststepper_model::Note;

use crate::app::App;
use crate::dialogs::{Dialog, frame};
use crate::files::blocking;
use crate::kit::{SMALL, TEXT, label, letter, text_button};
use crate::message::{Message, ScriptAct};
use crate::presets::file_name;
use crate::script::{self, BUILT_IN, Context, Kind, Knob, Outcome};
use crate::settings;
use crate::theme::{self, Look, colors};

const EXTENSION: &str = "rhai";
const FIRST: &str = "for n in notes {\n    n.velocity = random(0.5, 1.0);\n}\n";
const WORDS: &str = "step  beat  bar  length  root  bpm  note(key, start, length)  n.copy()  random(a, b)  \
    degree(key)  scale_key(degree)  to_scale(key)  ask(\"Name\", value, low, high)";

pub struct Desk {
    pub content: text_editor::Content,
    pub name: String,
    pub knobs: Vec<Knob>,
    pub outcome: Outcome,
    pub running: bool,
    values: BTreeMap<String, f64>,
    round: Option<Round>,
    seed: u64,
}

struct Round {
    before: Vec<(Note, bool)>,
    after: Vec<(Note, bool)>,
}

impl Desk {
    fn new(name: &str, code: &str, seed: u64) -> Self {
        Self {
            content: text_editor::Content::with_text(code),
            name: name.into(),
            knobs: Vec::new(),
            outcome: Outcome::default(),
            running: false,
            values: BTreeMap::new(),
            round: None,
            seed,
        }
    }
}

impl App {
    fn scripts_folder(&self) -> PathBuf {
        self.own.as_ref().map_or_else(settings::scripts_dir, |own| own.join("scripts"))
    }

    pub fn own_scripts(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.scripts_folder()).into_iter().flatten().flatten().map(|f| f.path());
        let scripts = files.filter(|p| p.extension().is_some_and(|e| e == EXTENSION));
        let mut names: Vec<String> = scripts.filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).collect();
        names.sort_by_key(|n| n.to_lowercase());
        names
    }

    fn script_path(&self, name: &str) -> PathBuf {
        self.scripts_folder().join(format!("{}.{EXTENSION}", file_name(name)))
    }

    fn script_context(&self, seed: u64) -> Context {
        Context {
            grid: self.notes.snap.ticks(self.project().meter),
            length: self.current_pattern().length(),
            meter: self.project().meter,
            bpm: self.project().bpm,
            root: self.notes.root,
            scale: self.notes.note_scale,
            seed,
        }
    }

    fn learn_knobs(&mut self) {
        let context = self.script_context(1);
        let notes: Vec<Note> = self.current_notes().into_iter().map(|n| n.0).collect();
        if let Some(desk) = &mut self.desk {
            let code = desk.content.text();
            let outcome = script::run(&code, &notes, &context, &desk.values);
            desk.knobs = outcome.knobs;
            desk.outcome = Outcome { error: outcome.error, ..Outcome::default() };
        }
    }

    fn run_script(&mut self) -> Task<Message> {
        let now = self.current_notes();
        let seed = self.desk.as_ref().map_or(0, |d| d.seed + 1);
        let context = self.script_context(seed);
        let Some(desk) = self.desk.as_mut().filter(|d| !d.running) else { return Task::none() };
        (desk.seed, desk.running) = (seed, true);
        let sorted = |notes: &[(Note, bool)]| {
            let mut notes: Vec<Note> = notes.iter().map(|n| n.0).collect();
            notes.sort_by_key(|n| (n.start, n.key));
            notes
        };
        let before = match desk.round.take() {
            Some(round) if sorted(&round.after) == sorted(&now) => round.before,
            _ => now,
        };
        let any = before.iter().any(|n| n.1);
        let notes: Vec<Note> = before.iter().filter(|n| n.1 || !any).map(|n| n.0).collect();
        desk.round = Some(Round { before, after: Vec::new() });
        let (code, values) = (desk.content.text(), desk.values.clone());
        Task::perform(blocking(move || script::run(&code, &notes, &context, &values)), |done| Message::Script(ScriptAct::Done(done)))
    }

    fn script_done(&mut self, outcome: Outcome) {
        let Some(desk) = &mut self.desk else { return };
        desk.running = false;
        if !outcome.knobs.is_empty() || outcome.error.is_none() {
            desk.knobs.clone_from(&outcome.knobs);
        }
        let failed = outcome.error.is_some();
        let notes = outcome.notes.clone();
        desk.outcome = outcome;
        let Some(round) = desk.round.as_mut().filter(|_| !failed) else { return };
        let any = round.before.iter().any(|n| n.1);
        let rest = round.before.iter().filter(|n| any && !n.1).copied();
        let mut after: Vec<(Note, bool)> = notes.into_iter().map(|n| (n, any)).chain(rest).collect();
        after.sort_by_key(|n| (n.0.start, n.0.key));
        after.dedup_by_key(|n| (n.0.start, n.0.key));
        round.after.clone_from(&after);
        let name = format!("Script {}", desk.name);
        self.put_notes(after, &name, true);
    }

    pub fn script_act(&mut self, act: ScriptAct) -> Task<Message> {
        match act {
            ScriptAct::Open => {
                if self.channel.is_none() {
                    self.error("Choose a channel first");
                    return Task::none();
                }
                if self.desk.is_none() {
                    self.desk = Some(Desk::new(BUILT_IN[0].0, BUILT_IN[0].1, self.history.revision()));
                }
                self.learn_knobs();
                self.dialog = Some(Dialog::Script);
            }
            ScriptAct::Choose(name, is_own) => {
                let code = if is_own {
                    std::fs::read_to_string(self.script_path(&name)).map_err(|e| e.to_string())
                } else {
                    BUILT_IN.iter().find(|b| b.0 == name).map(|b| b.1.to_string()).ok_or_else(|| "it does not exist".into())
                };
                let old = self.desk.take();
                match code {
                    Ok(code) => {
                        self.desk = Some(Desk::new(&name, &code, old.as_ref().map_or(0, |d| d.seed)));
                        self.learn_knobs();
                    }
                    Err(e) => {
                        self.desk = old;
                        self.error(format!("The script {name} could not be read: {e}"));
                    }
                }
            }
            ScriptAct::New => self.desk = Some(Desk::new("My script", FIRST, 0)),
            ScriptAct::Edit(action) => {
                if let Some(desk) = &mut self.desk {
                    desk.content.perform(action);
                }
            }
            ScriptAct::Name(name) => {
                if let Some(desk) = &mut self.desk {
                    desk.name = name;
                }
            }
            ScriptAct::Value(name, value) => {
                if let Some(desk) = &mut self.desk {
                    desk.knobs.iter_mut().filter(|k| k.name == name).for_each(|k| k.value = value);
                    desk.values.insert(name, value);
                }
            }
            ScriptAct::Run => return self.run_script(),
            ScriptAct::Done(outcome) => self.script_done(outcome),
            ScriptAct::Save => {
                let Some((name, code)) = self.desk.as_ref().map(|d| (file_name(&d.name), d.content.text())) else { return Task::none() };
                if name.is_empty() {
                    self.error("Give the script a name first");
                    return Task::none();
                }
                let path = self.script_path(&name);
                let saved = std::fs::create_dir_all(self.scripts_folder()).and_then(|()| std::fs::write(&path, code));
                match saved {
                    Ok(()) => self.toast(format!("Saved {}", path.display())),
                    Err(e) => self.error(format!("The script could not be saved: {e}")),
                }
            }
            ScriptAct::Remove(name) => match std::fs::remove_file(self.script_path(&name)) {
                Ok(()) => self.toast(format!("Deleted the script {name}")),
                Err(e) => self.error(format!("The script could not be deleted: {e}")),
            },
        }
        Task::none()
    }

    fn script_list<'a>(&self, desk: &Desk) -> Element<'a, Message> {
        let c = colors();
        let line = |name: String, is_own: bool| -> Element<'a, Message> {
            let look = if desk.name == name { Look::On } else { Look::Row };
            let choose = button(label(name.clone(), TEXT, c.text))
                .width(Length::Fill)
                .padding([4, 8])
                .style(theme::button_style(look))
                .on_press(Message::Script(ScriptAct::Choose(name.clone(), is_own)));
            if !is_own {
                return choose.into();
            }
            let remove = crate::kit::small_icon("trash", "Delete this script", Look::Plain, Some(Message::Script(ScriptAct::Remove(name))));
            row![choose, remove].align_y(Alignment::Center).into()
        };
        let own = self.own_scripts();
        let mut list = column![label("Included", SMALL, c.muted)].spacing(2);
        list = list.extend(BUILT_IN.iter().map(|b| line(b.0.into(), false)));
        list = list.push(space::vertical().height(8)).push(label("Yours", SMALL, c.muted));
        if own.is_empty() {
            list = list.push(label("Saved scripts are listed here", SMALL, c.faint));
        }
        list = list.extend(own.into_iter().map(|name| line(name, true)));
        list = list.push(text_button("New script", Look::Raised, Some(Message::Script(ScriptAct::New))));
        scrollable(list).height(Length::Fill).style(theme::scroll).into()
    }

    fn script_knobs<'a>(&self, desk: &'a Desk) -> Element<'a, Message> {
        let c = colors();
        let knob = |knob: &'a Knob| -> Element<'a, Message> {
            let send = |value: f64| Message::Script(ScriptAct::Value(knob.name.clone(), value));
            if knob.kind == Kind::Switch {
                let on = knob.value >= 0.5;
                let switch = letter(if on { "On" } else { "Off" }, &knob.name, on, c.accent, send(if on { 0.0 } else { 1.0 }));
                return row![label(&knob.name, SMALL, c.soft).width(Length::Fill), switch].align_y(Alignment::Center).into();
            }
            let text = if knob.kind == Kind::Whole { format!("{:.0}", knob.value) } else { format!("{:.2}", knob.value) };
            let step = if knob.kind == Kind::Whole { 1.0 } else { (knob.high - knob.low) / 200.0 };
            column![
                row![label(&knob.name, SMALL, c.soft).width(Length::Fill), label(text, SMALL, c.text)],
                slider(knob.low..=knob.high.max(knob.low + 1e-6), knob.value, send).step(step.max(1e-6)),
            ]
            .spacing(3)
            .into()
        };
        let list = column(desk.knobs.iter().map(knob)).spacing(12);
        scrollable(container(list).padding(iced::Padding { right: 12.0, ..Default::default() })).height(Length::Fill).style(theme::scroll).into()
    }

    pub fn script_view<'a>(&'a self, desk: &'a Desk) -> Element<'a, Message> {
        let c = colors();
        let act = |act| Message::Script(act);
        let name = text_input("Name", &desk.name)
            .on_input(move |t| act(ScriptAct::Name(t)))
            .size(TEXT)
            .padding([5, 8])
            .width(Length::Fill)
            .style(theme::input);
        let code = text_editor(&desk.content)
            .on_action(move |a| act(ScriptAct::Edit(a)))
            .font(Font::MONOSPACE)
            .size(TEXT)
            .padding(10)
            .height(Length::Fill)
            .style(theme::text_area);
        let selected = self.current_notes().iter().filter(|n| n.1).count();
        let whole = if selected == 0 { "Works on all notes of the channel".into() } else { format!("Works on {selected} selected notes") };
        let state = match &desk.outcome {
            _ if desk.running => label("Running", SMALL, c.muted),
            Outcome { error: Some(error), .. } => label(error.clone(), SMALL, c.danger),
            Outcome { printed, .. } if !printed.is_empty() => label(printed.trim_end(), SMALL, c.text),
            _ => label(whole, SMALL, c.muted),
        };
        let run = (!desk.running).then_some(act(ScriptAct::Run));
        let body = row![
            container(self.script_list(desk)).width(170),
            column![
                row![name, text_button("Save", Look::Raised, Some(act(ScriptAct::Save)))].spacing(6),
                code,
                label(WORDS, SMALL, c.faint),
                container(scrollable(state).style(theme::scroll).width(Length::Fill)).height(44),
            ]
            .spacing(8)
            .width(Length::Fill),
            container(self.script_knobs(desk)).width(190),
        ]
        .spacing(16)
        .height(430);
        let hint = label("Run starts from the same notes until something else changes them", SMALL, c.muted);
        let foot = vec![container(hint).center_y(30).into(), text_button("Close", Look::Raised, Some(Message::CloseDialog)), text_button("Run", Look::Accent, run)];
        mouse_area(frame("Scripts for notes".into(), 940.0, body.into(), foot)).into()
    }
}
