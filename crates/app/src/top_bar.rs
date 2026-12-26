use iced::widget::{column, container, row, space};
use iced::{Alignment, Element, Length, Size};
use zestloops_model::{Meter, ParamOwner, PatternId};

use crate::app::{App, MeterKey};
use crate::kit::{SMALL, Shape, TEXT, choose, control, icon_button, label, menu_button, meter, press_at, text_button, tip};
use crate::message::{Message, Popup};
use crate::params;
use crate::theme::{self, Look, colors};

#[derive(Debug, Clone, PartialEq)]
struct PatternName(PatternId, String);

impl std::fmt::Display for PatternName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Signature(Meter);

impl std::fmt::Display for Signature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.0.beats, self.0.unit)
    }
}

const SIGNATURES: [(u32, u32); 10] =
    [(2, 4), (3, 4), (4, 4), (5, 4), (6, 4), (7, 4), (5, 8), (6, 8), (7, 8), (12, 8)];

fn clock(seconds: f64) -> String {
    format!("{}:{:05.2}", (seconds / 60.0) as u32, seconds % 60.0)
}

impl App {
    pub fn top_bar(&self) -> Element<'_, Message> {
        let c = colors();
        let project = self.project();
        let playing = self.is_playing();
        let on = |on: bool| if on { Look::On } else { Look::Plain };
        let undo = self.history.undo_label().map(|_| Message::Undo);
        let redo = self.history.redo_label().map(|_| Message::Redo);
        let undo_hint = self.history.undo_label().map_or("Undo".into(), |l| format!("Undo {}", l.to_lowercase()));
        let redo_hint = self.history.redo_label().map_or("Redo".into(), |l| format!("Redo {}", l.to_lowercase()));
        let file = press_at(container(crate::icons::icon("menu", 16.0, c.soft)).padding(6)).left(|at| Message::OpenPopup(Popup::File, at));
        let tempo = params::target(ParamOwner::Project, "tempo");
        let tempo = self
            .shown(&tempo)
            .map(|param| tip(control(tempo, param, Shape::Number, Size::new(64.0, 26.0), c.text), "Tempo: drag, scroll or double-click"));
        let mut signatures: Vec<Signature> = SIGNATURES.iter().map(|s| Signature(Meter::new(s.0, s.1))).collect();
        if !signatures.contains(&Signature(project.meter)) {
            signatures.push(Signature(project.meter));
        }
        let tick = self.tick();
        let seconds = self.controller.shared.seconds.load();
        let place = if self.song_mode { project.meter_map().label(tick) } else { project.meter.label(tick) };
        let place = column![label(place, 15.0, c.text), label(clock(seconds), 10.0, c.muted)].width(76);
        let mode = row![
            text_button("Pattern", if self.song_mode { Look::Plain } else { Look::On }, Some(Message::SongMode(false))),
            text_button("Song", if self.song_mode { Look::On } else { Look::Plain }, Some(Message::SongMode(true))),
        ];
        let patterns: Vec<PatternName> = project.patterns.iter().map(|p| PatternName(p.id, p.name.clone())).collect();
        let current = patterns.iter().find(|p| p.0 == self.pattern).cloned();
        let chosen = self.pattern;
        let level = self.level(MeterKey::Track(project.master().id));
        let transport = row![
            tip(file, "Project"),
            icon_button("undo", &undo_hint, Look::Plain, undo),
            icon_button("redo", &redo_hint, Look::Plain, redo),
            space::horizontal().width(8),
            icon_button(if playing { "stop" } else { "play" }, "Play or stop (space)", if playing { Look::On } else { Look::Accent }, Some(Message::Play)),
            icon_button("left", "Go to the start", Look::Plain, Some(Message::Stop)),
            icon_button("record", "Record notes (Ctrl+R)", if self.record { Look::Danger } else { Look::Plain }, Some(Message::Record)),
            icon_button("mic", "Also record the sound input", on(self.record_audio), Some(Message::RecordAudio)),
            icon_button("metronome", "Metronome (Ctrl+M)", on(self.settings.metronome), Some(Message::Metronome)),
            space::horizontal().width(8),
            mode,
            space::horizontal().width(8),
            container(row![tempo, label("BPM", 10.0, c.muted)].align_y(Alignment::Center)).padding([0, 6]).style(theme::inset),
            tip(text_button("Tap", Look::Plain, Some(Message::Tap)), "Tap the tempo (Ctrl+T)"),
            choose(signatures, Some(Signature(project.meter)), 70, |s| Message::Meter(s.0)),
            place,
        ]
        .spacing(5)
        .align_y(Alignment::Center);
        let patterns = row![
            icon_button("left", "Previous pattern (- on the number pad)", Look::Plain, Some(Message::NextPattern(-1))),
            press_at(choose(patterns, current, 160, |p| Message::Pattern(p.0))).right(move |at| Message::PatternMenu(chosen, at)),
            icon_button("right", "Next pattern (+ on the number pad)", Look::Plain, Some(Message::NextPattern(1))),
            icon_button("plus", "New pattern (F4)", Look::Plain, Some(Message::NamePattern)),
            menu_button(label("...", TEXT, c.soft).into(), "Pattern menu", |at| Message::OpenPopup(Popup::Pattern, at)),
        ]
        .spacing(5)
        .align_y(Alignment::Center);
        let output = row![
            icon_button("sidebar", "Browser (F9)", on(self.browser_open), Some(Message::ToggleBrowser)),
            meter(level, 110, 12),
        ]
        .spacing(5)
        .align_y(Alignment::Center);
        let bar: Element<Message> = if self.width() < 1220.0 {
            column![transport, row![patterns, space::horizontal(), output]].spacing(6).into()
        } else {
            row![transport, space::horizontal(), patterns, space::horizontal(), output].align_y(Alignment::Center).into()
        };
        container(bar).padding([7, 10]).width(Length::Fill).style(theme::panel).into()
    }

    pub fn status_bar(&self) -> Element<'_, Message> {
        let c = colors();
        let hint = self.hint.as_ref().and_then(|target| {
            let param = params::get(self.project(), &self.controller.plugins, target)?;
            let more = if params::can_automate(target) { ". Right-click the control to automate it" } else { "" };
            Some(format!("{}, {}: {}{more}", params::owner_name(self.project(), target), param.name, param.text()))
        });
        let shared = &self.controller.shared;
        let sound = if self.info.connected {
            format!("{:.0} Hz, {} frames", self.info.rate, self.info.frames)
        } else {
            "No sound output".into()
        };
        let voices = shared.voices.load(std::sync::atomic::Ordering::Relaxed);
        let count = |n: u32, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let load = format!("{:.0}% load, {}", shared.load.load() * 100.0, count(voices, "voice", "voices"));
        let dropouts = match self.device.overruns() {
            0 => String::new(),
            n => count(n, "dropout", "dropouts"),
        };
        let bay: Element<Message> = if self.bay_running {
            press_at(row![crate::icons::icon("link", 12.0, c.accent), label("ZestBay", SMALL, c.accent)].spacing(4))
                .left(|at| Message::OpenPopup(Popup::ZestBay, at))
                .into()
        } else {
            space::horizontal().width(0).into()
        };
        let bar = row![
            label(hint.unwrap_or_default(), SMALL, c.soft),
            space::horizontal(),
            bay,
        ]
        .extend((!self.keyboards.is_empty()).then(|| self.keyboard_light()))
        .extend([
            label(dropouts, SMALL, c.warm).into(),
            press_at(label(load, SMALL, c.muted)).left(|at| Message::OpenPopup(Popup::Load, at)).into(),
            label(sound, SMALL, if self.info.connected { c.muted } else { c.warm }).into(),
        ])
        .spacing(16)
        .align_y(Alignment::Center);
        container(bar).padding([3, 10]).width(Length::Fill).style(theme::panel).into()
    }
}
