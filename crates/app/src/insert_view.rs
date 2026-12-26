use iced::widget::{column, row, space};
use iced::{Alignment, Element};
use zeststepper_engine::insert::{DELAY, KIND};
use zeststepper_model::{Device, MixerTrack, ParamOwner, ParamTarget, Project, SlotId};

use zeststepper_audio::track_ports::port_names;

use crate::app::App;
use crate::kit::{SMALL, chip, label, menu_button, text_button};
use crate::message::{Message, Popup};
use crate::mixer::source_name;
use crate::theme::{Look, colors};

pub fn is_insert(device: &Device) -> bool {
    matches!(device, Device::BuiltIn { kind, .. } if kind == KIND)
}

pub fn insert_name(track: &MixerTrack) -> String {
    format!("{} insert", track.name)
}

pub fn has_inserts(project: &Project) -> bool {
    project.tracks.iter().flat_map(|t| &t.slots).any(|s| s.enabled && is_insert(&s.device))
}

impl App {
    pub fn insert_view(&self, id: SlotId) -> Element<'_, Message> {
        let c = colors();
        let Some(slot) = self.project().slot(id) else { return row![].into() };
        let name = |end: &Option<zeststepper_model::TrackSource>| end.as_ref().map_or("Connected by hand".into(), source_name);
        let pick = |icon, end, hint, is_send| {
            menu_button(chip(icon, name(end)), hint, move |at| Message::OpenPopup(Popup::InsertEnd(id, is_send), at))
        };
        let wanted = self.track_ports();
        let own = wanted.iter().find(|p| p.track == id.0).map(|p| port_names(p, &wanted)[0].clone());
        let ports = own.unwrap_or_default().trim_end_matches("_l").trim_end_matches(" in").to_string();
        let measure = self.device.is_real().then_some(Message::MeasureInsert(id));
        column![
            row![
                label("Send to", SMALL, c.muted),
                pick("right", &slot.goes_to, "Where the sound goes", true),
                space::horizontal().width(12),
                label("Comes back from", SMALL, c.muted),
                pick("left", &slot.comes_from, "Where the changed sound comes from", false),
                space::horizontal().width(12),
                text_button("Measure the round trip", Look::Raised, measure),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            label(
                format!("Ports: {ports} out, {ports} in. Until something is connected to the input, the sound passes unchanged. Exports leave the insert out."),
                SMALL,
                c.muted
            ),
        ]
        .spacing(10)
        .into()
    }

    pub fn set_round_trip(&mut self, id: SlotId, frames: Option<u32>) {
        let Some(frames) = frames else {
            return self.error("Nothing came back. Connect the output and the input of the insert, then measure again");
        };
        let target = ParamTarget { owner: ParamOwner::Slot(id), param: DELAY.into() };
        self.set_param(target, frames as f32, true);
        let time = frames as f32 * 1000.0 / self.controller.rate();
        self.toast(format!("The round trip takes {frames} frames, {time:.1} ms"));
    }
}
