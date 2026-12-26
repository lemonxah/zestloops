use iced::widget::{button, column, container, row, scrollable, space};
use iced::{Alignment, Element, Length, Size, Theme};
use zeststepper_model::{EffectSlot, MixerTrack, TrackId, TrackSource};

use crate::app::{App, MeterKey};
use crate::drag::Spot;
use crate::kit::{
    SMALL, Shape, TEXT, chip, control, icon_button, knob, label, letter, menu_button, meter, press_at, sideways, small_icon, text_button, tip,
};
use crate::message::{Dock, Message, Popup};
use crate::params;
use crate::theme::{self, Look, colors, mix, rgb};

const STRIP: f32 = 76.0;

pub fn source_name(source: &TrackSource) -> String {
    match (source.left, source.right) {
        (0, 1) => source.name.clone(),
        (left, right) if left == right => format!("{}, {}", source.name, left + 1),
        (left, right) => format!("{}, {} and {}", source.name, left + 1, right + 1),
    }
}

impl App {
    fn strip<'a>(&'a self, index: usize, track: &'a MixerTrack) -> Element<'a, Message> {
        let c = colors();
        let id = track.id;
        let color = rgb(track.color);
        let selected = self.track == id;
        let get = |param: &str| {
            let target = params::track(id, param);
            self.shown(&target).map(|p| (target, p))
        };
        let height = (self.page_height(Dock::Mixer) - 218.0).max(70.0);
        let level = self.level(MeterKey::Track(id));
        let fader = get("volume").map(|(target, param)| {
            let hint = param.text();
            tip(control(target, param, Shape::Fader, Size::new(26.0, height), color), hint)
        });
        let pan = get("pan").map(|(target, param)| knob(target, param, 26.0, color));
        let volume = get("volume").map(|(_, p)| p.text()).unwrap_or_default();
        let number = if index == 0 { "Master".to_string() } else { index.to_string() };
        let name = container(label(&track.name, SMALL, c.text).wrapping(iced::widget::text::Wrapping::None))
            .clip(true)
            .center_x(Length::Fill);
        let style = move |_: &Theme| container::Style {
            background: Some((if selected { mix(c.surface, color, 0.22) } else { c.surface }).into()),
            border: theme::border(if selected { color } else { c.line_soft }, 6.0),
            ..container::Style::default()
        };
        let slots = track.slots.iter().filter(|s| s.enabled).count();
        let body = column![
            container(space::horizontal().height(3)).width(Length::Fill).style(move |_: &Theme| container::Style {
                background: Some(color.into()),
                border: iced::Border { radius: 2.0.into(), ..Default::default() },
                ..container::Style::default()
            }),
            label(number, 10.0, c.muted),
            name,
            pan,
            row![meter(level, 10, height), fader].spacing(6).align_y(Alignment::Center),
            label(volume, 10.0, c.soft),
            row![
                letter("M", "Mute", track.mute, c.warm, Message::MuteTrack(id)),
                letter("S", "Solo", track.solo, c.accent, Message::SoloTrack(id)),
                track.takes_in.then(|| letter("R", "Record this input", track.armed, c.danger, Message::ArmTrack(id))),
            ]
            .spacing(4),
            label(if track.frozen.is_some() { "frozen".into() } else if slots == 0 { "-".into() } else { format!("{slots} fx") }, 10.0, if slots == 0 { c.faint } else { c.audio }),
        ]
        .spacing(5)
        .padding(6)
        .align_x(Alignment::Center);
        let strip = press_at(container(body).width(STRIP).style(style))
            .left(move |_| Message::Track(id))
            .right(move |at| Message::OpenPopup(Popup::Track(id), at));
        self.drop_zone(Spot::Track(id), strip)
    }

    fn slot_row<'a>(&'a self, index: usize, slot: &'a EffectSlot) -> Element<'a, Message> {
        let c = colors();
        let id = slot.id;
        let target = params::slot(id, "slot_mix");
        let mix_knob = self.shown(&target).map(|p| knob(target, p, 22.0, c.accent));
        let color = if slot.enabled { c.text } else { c.faint };
        let selected = self.slot == Some(id);
        let name = button(label(params::device_name(&slot.device), TEXT, color).wrapping(iced::widget::text::Wrapping::None))
            .padding([4, 8])
            .width(Length::Fill)
            .style(theme::button_style(if selected { Look::On } else { Look::Raised }))
            .on_press(Message::OpenSlot(id));
        let name = press_at(name).right(move |at| Message::OpenPopup(Popup::Slot(id), at));
        row![
            label(format!("{}", index + 1), 10.0, c.faint),
            small_icon("power", "Switch on or off", if slot.enabled { Look::On } else { Look::Plain }, Some(Message::ToggleSlot(id))),
            name,
            mix_knob,
            self.limit_button(slot),
            small_icon("up", "Move up", Look::Plain, (index > 0).then_some(Message::MoveSlot(id, -1))),
            small_icon("down", "Move down", Look::Plain, Some(Message::MoveSlot(id, 1))),
            small_icon("close", "Remove", Look::Plain, Some(Message::RemoveSlot(id))),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
    }

    fn route_row<'a>(&'a self, from: TrackId, to: TrackId) -> Element<'a, Message> {
        let c = colors();
        let target = params::send(from, to);
        let level = params::get(self.project(), &self.controller.plugins, &target);
        let text = level.as_ref().map(|p| p.text()).unwrap_or_default();
        let name = self.project().track(to).map_or("", |t| t.name.as_str());
        let before = self.project().track(from).is_some_and(|t| t.sends.iter().any(|s| s.to == to && s.before));
        row![
            level.map(|p| knob(target, p, 22.0, c.audio)),
            label(name, TEXT, c.text).width(Length::Fill),
            label(text, SMALL, c.muted),
            letter("P", "Take the sound before the fader", before, c.audio, Message::SendBefore(from, to)),
            small_icon("close", "Remove this route", Look::Plain, Some(Message::ToggleSend(from, to))),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
    }

    fn track_panel(&self) -> Element<'_, Message> {
        let c = colors();
        let project = self.project();
        let track = project.track(self.track).unwrap_or(project.master());
        let id = track.id;
        let is_master = id == project.master().id;
        let slots = track.slots.iter().enumerate().map(|(i, slot)| self.slot_row(i, slot));
        let add = menu_button(chip("plus", "Add effect"), "", move |at| Message::OpenPopup(Popup::AddEffect(id), at));
        let width = params::track(id, "width");
        let width_knob = self.shown(&width).map(|p| knob(width, p, 24.0, c.accent));
        let frozen = track.frozen.map(|_| {
            row![
                label("Frozen: the song plays a recording of this track", SMALL, c.audio).width(Length::Fill),
                text_button("Unfreeze", Look::Raised, Some(Message::Unfreeze(id))),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
        });
        let input = track.takes_in.then(|| {
            let from = track.source.as_ref().map_or("Connected by hand".into(), source_name);
            let pick = menu_button(chip("mic", from), "Where the sound comes from", move |at| Message::OpenPopup(Popup::TrackSource(id), at));
            row![
                container(pick).clip(true).width(Length::Fill),
                letter("R", "Record this input while the microphone button is on", track.armed, c.danger, Message::ArmTrack(id)),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
        });
        let mut content = column![
            row![
                label(&track.name, 14.0, c.text),
                space::horizontal(),
                label("Width", SMALL, c.muted),
                width_knob,
                letter("Ø", "Flip polarity", track.invert, c.warm, Message::InvertTrack(id)),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            row![
                label("Own ports", SMALL, c.muted),
                space::horizontal(),
                letter("In", "Ports that other programs and sound inputs can play into", track.takes_in, c.audio, Message::TrackIn(id)),
                letter("Out", "Ports with only the sound of this track", track.gives_out, c.audio, Message::TrackOut(id)),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            input,
            frozen,
            column(slots).spacing(4),
            add,
        ]
        .spacing(8);
        if !is_master {
            let routes = track.sends.iter().map(|s| self.route_row(id, s.to));
            let route = menu_button(chip("plus", "Add route"), "Send this track to another one", move |at| {
                Message::OpenPopup(Popup::AddRoute(id), at)
            });
            content = content.push(label("Goes to", SMALL, c.muted)).push(column(routes).spacing(4)).push(route);
        }
        let list = scrollable(container(content).padding(iced::Padding { right: 12.0, ..Default::default() })).style(theme::scroll);
        self.drop_zone(Spot::Track(id), container(list.height(Length::Fill)).width(330).padding(10).style(theme::surface))
    }

    pub fn mixer_view(&self) -> Element<'_, Message> {
        let project = self.project();
        let master = self.strip(0, project.master());
        let strips = project.tracks.iter().enumerate().skip(1).map(|(i, track)| self.strip(i, track));
        let add = icon_button("plus", "Add a mixer track", Look::Raised, Some(Message::AddTrack));
        let strips = scrollable(
            row![row(strips).spacing(4), container(add).padding(10)]
                .padding(iced::Padding { bottom: 12.0, ..Default::default() })
                .align_y(Alignment::Center),
        )
        .direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(8).scroller_width(8)))
        .style(theme::scroll)
        .width(Length::Fill)
        .height(Length::Fill);
        let strips = sideways(strips);
        container(row![master, strips, self.track_panel()].spacing(8)).padding(8).into()
    }
}
