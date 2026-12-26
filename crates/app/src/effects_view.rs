use iced::widget::{button, container, row, text::Wrapping};
use iced::{Alignment, Color, Element, Length, Theme};
use zestloops_model::{Channel, ChannelId, Device, EffectSlot, MAX_SLOTS, MAX_TRACKS, MixerTrack, PatternId, Project, SlotId, TrackId};

use crate::app::App;
use crate::kit::{SMALL, chip, knob_about, label, menu_button, press_at, small_icon, tip};
use crate::message::{DeviceChoice, Dock, Message, Popup};
use crate::params;
use crate::theme::{self, Look, colors, fade, mix, rgb};

fn boxed<'a>(color: Color, content: iced::widget::Row<'a, Message>) -> Element<'a, Message> {
    let c = colors();
    let style = move |_: &Theme| container::Style {
        background: Some(mix(c.panel, color, 0.12).into()),
        border: theme::border(mix(c.line, color, 0.5), 6.0),
        ..container::Style::default()
    };
    container(content.spacing(6).align_y(Alignment::Center).wrap().vertical_spacing(4)).padding([4, 8]).style(style).into()
}

impl App {
    fn names_of(&self, patterns: &[PatternId]) -> String {
        let names: Vec<&str> = patterns.iter().filter_map(|id| self.project().pattern(*id)).map(|p| p.name.as_str()).collect();
        names.join(", ")
    }

    pub fn limit_text(&self, slot: &EffectSlot) -> Option<String> {
        (!slot.only_in.is_empty()).then(|| format!("Works only in {}", self.names_of(&slot.only_in)))
    }

    pub fn limit_button(&self, slot: &EffectSlot) -> Element<'_, Message> {
        let pattern = self.current_pattern();
        let is_limited = slot.only_in.contains(&pattern.id);
        let hint = match self.limit_text(slot) {
            Some(text) if is_limited => format!("{text}. Click to take {} off", pattern.name),
            Some(text) => format!("{text}. Click to add {}", pattern.name),
            None => format!("Let it work only while {} plays", pattern.name),
        };
        let look = if is_limited { Look::On } else { Look::Plain };
        small_icon("steps", &hint, look, Some(Message::LimitSlot(slot.id, pattern.id)))
    }

    fn effect_chip<'a>(&'a self, slot: &'a EffectSlot, on: Option<&'a MixerTrack>, color: Color) -> Element<'a, Message> {
        let c = colors();
        let id = slot.id;
        let works = slot.enabled && slot.works_in(self.pattern);
        let is_open = self.shows(Dock::Device) && self.slot == Some(id);
        let mut name = row![label(params::device_name(&slot.device), SMALL, if works { c.text } else { c.faint }).wrapping(Wrapping::None)].spacing(5);
        if let Some(track) = on {
            name = name.push(label(&track.name, SMALL, c.muted).wrapping(Wrapping::None));
        }
        let open = button(name)
            .padding([3, 6])
            .style(theme::button_style(if is_open { Look::On } else { Look::Plain }))
            .on_press(Message::OpenSlot(id));
        let open = press_at(open).right(move |at| Message::OpenPopup(Popup::Slot(id), at));
        let target = params::slot(id, "slot_mix");
        let amount = self.shown(&target).map(|p| knob_about(target, p, 20.0, color, "How much of the effect is heard"));
        let power = small_icon("power", "Switch on or off", if slot.enabled { Look::On } else { Look::Plain }, Some(Message::ToggleSlot(id)));
        let style = move |_: &Theme| container::Style {
            background: Some(c.raised.into()),
            border: theme::border(if works { c.line } else { fade(c.line, 0.5) }, 5.0),
            ..container::Style::default()
        };
        container(row![power, open, amount, self.limit_button(slot)].spacing(2).align_y(Alignment::Center)).padding([0, 3]).center_y(26).style(style).into()
    }

    fn channel_effects<'a>(&'a self, channel: &'a Channel) -> Element<'a, Message> {
        let c = colors();
        let project = self.project();
        let (id, color) = (channel.id, rgb(channel.color));
        let is_open = self.shows(Dock::Device) && self.slot.is_none();
        let instrument = button(label(params::device_name(&channel.device), SMALL, c.text).wrapping(Wrapping::None))
            .padding([5, 8])
            .style(theme::button_style(if is_open { Look::On } else { Look::Raised }))
            .on_press(Message::OpenChannel(id));
        let mut chain = row![
            label(&channel.name, SMALL, color).wrapping(Wrapping::None),
            tip(instrument, "Open the instrument"),
        ];
        let track = project.track(channel.track).unwrap_or(project.master());
        let is_shared = project.is_shared(track.id, id);
        if is_shared {
            let place = button(label(&track.name, SMALL, c.muted).wrapping(Wrapping::None))
                .padding([5, 6])
                .style(theme::button_style(Look::Plain))
                .on_press(Message::ShowTrack(track.id));
            chain = chain.push(tip(place, "Other channels go through this mixer track too. Click to see it"));
        }
        if track.id != project.master().id {
            chain = chain.extend(track.slots.iter().map(|slot| self.effect_chip(slot, None, color)));
        }
        let add = menu_button(chip("plus", "Effect"), "Add an effect that only this channel goes through", move |at| {
            Message::OpenPopup(Popup::AddChannelEffect(id), at)
        });
        boxed(color, chain.push(add))
    }

    fn pattern_effects(&self) -> Element<'_, Message> {
        let c = colors();
        let pattern = self.current_pattern();
        let (id, color) = (pattern.id, rgb(pattern.color));
        let slots = self.project().effects_only_in(id).map(|(track, slot)| self.effect_chip(slot, Some(track), color));
        let mut list = row![label(format!("Only in {}", pattern.name), SMALL, c.soft).wrapping(Wrapping::None)];
        list = list.extend(slots);
        let add = menu_button(chip("plus", "Effect"), "Add an effect on the Master that works only while this pattern plays", move |at| {
            Message::OpenPopup(Popup::AddPatternEffect(id), at)
        });
        boxed(color, list.push(add))
    }

    pub fn effects_strip(&self) -> Element<'_, Message> {
        let channel = self.current_channel().map(|channel| self.channel_effects(channel));
        let boxes = row![].extend(channel).push(self.pattern_effects()).spacing(8).wrap().vertical_spacing(6);
        container(boxes).width(Length::Fill).into()
    }

    pub fn is_beside(&self, slot: Option<SlotId>) -> bool {
        let Some(slot) = slot else { return true };
        let project = self.project();
        let on_channel = self.current_channel().and_then(|c| project.track(c.track)).is_some_and(|t| t.slots.iter().any(|s| s.id == slot));
        on_channel || project.effects_only_in(self.pattern).any(|(_, s)| s.id == slot)
    }

    fn put_effect(&mut self, choice: &DeviceChoice, add: impl FnOnce(&mut Project, Device) -> Option<SlotId>) {
        let Some((_, device)) = self.device_of(choice) else { return };
        match self.edit("Add effect", |p| add(p, device)) {
            Some(slot) => self.open_slot(slot),
            None => self.error(format!("No room: a mixer track holds {MAX_SLOTS} effects and a song {MAX_TRACKS} mixer tracks")),
        }
    }

    pub fn add_effect(&mut self, track: TrackId, choice: &DeviceChoice) {
        self.put_effect(choice, |p, device| p.add_effect(track, device));
    }

    pub fn add_listed_effect(&mut self, choice: &DeviceChoice) {
        match self.channel.filter(|_| matches!(self.dock, Dock::Rack | Dock::Notes)) {
            Some(channel) => self.add_channel_effect(channel, choice),
            None => self.add_effect(self.track, choice),
        }
    }

    pub fn add_channel_effect(&mut self, channel: ChannelId, choice: &DeviceChoice) {
        self.select_channel(channel);
        self.put_effect(choice, |p, device| {
            let track = p.own_track(channel)?;
            p.add_effect(track, device)
        });
    }

    pub fn add_pattern_effect(&mut self, pattern: PatternId, choice: &DeviceChoice) {
        self.put_effect(choice, |p, device| {
            let slot = p.add_effect(p.master().id, device)?;
            p.limit_effect(slot, pattern);
            Some(slot)
        });
    }

    pub fn open_slot(&mut self, id: SlotId) {
        if let Some(track) = self.project().tracks.iter().find(|t| t.slots.iter().any(|s| s.id == id)) {
            self.track = track.id;
        }
        self.slot = Some(id);
        self.sound_clip = None;
        self.show_page(Dock::Device);
    }
}
