use std::collections::BTreeMap;
use std::path::PathBuf;

use iced::widget::{button, column, container, row, scrollable, space};
use iced::{Alignment, Color, Element, Length, Task, Theme, mouse};
use zeststepper_audio::sample_file;
use zeststepper_engine::PluginOwner;
use zeststepper_model::patch::{Part, Patch};
use zeststepper_model::{Device, SampleId};

use crate::app::App;
use crate::drag::Spot;
use crate::edit::{device_for, player_of, put_sample};
use crate::files::pick_files;
use crate::kit::{SMALL, TEXT, icon_button, label, sideways, text_button};
use crate::message::Message;
use crate::notes::key_name;
use crate::params::device_name;
use crate::patch_view::Pick;
use crate::theme::{self, Look, border, colors, mix};

pub const FIRST: u8 = 36;
const BANK: u8 = 16;
pub const BANKS: u8 = 5;
const ROOT: f32 = 60.0;
const SIDE: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Next,
    On(u8),
    Layer(u8),
}

#[derive(Debug, Clone)]
pub enum PadAct {
    Press(u8),
    Release,
    Choose(u32),
    Open(How),
    Add(Vec<PathBuf>, How),
    Bank(u8),
    Page(bool),
    Clear,
}

fn key_of(part: &Part) -> Option<u8> {
    (part.plays && part.mix.low == part.mix.high).then_some(part.mix.low as u8)
}

fn split_softness(patch: &mut Patch, key: u8) {
    let mut layers: Vec<&mut Part> = patch.parts.iter_mut().filter(|p| key_of(p) == Some(key)).collect();
    let count = layers.len().max(1) as f32;
    for (i, part) in layers.iter_mut().enumerate() {
        part.mix.soft = if i == 0 { 0.0 } else { (i as f32 * 128.0 / count).round() };
        part.mix.loud = ((i + 1) as f32 * 128.0 / count).round() - 1.0;
    }
}

fn put(patch: &mut Patch, sounds: &[(SampleId, String, &'static str)], how: How) -> Option<u32> {
    let mut last = None;
    for (number, (sample, name, player)) in sounds.iter().enumerate() {
        let taken = |patch: &Patch, key: u8| patch.parts.iter().any(|p| key_of(p) == Some(key));
        let next = |patch: &Patch, from: u8| (from..=127).find(|key| !taken(patch, *key));
        let key = match how {
            How::Next => next(patch, FIRST)?,
            How::On(key) if number == 0 => key,
            How::On(key) => next(patch, key)?,
            How::Layer(key) => key,
        };
        let old = patch.parts.iter_mut().find(|p| key_of(p) == Some(key) && how == How::On(key));
        if let Some(old) = old {
            match &mut old.device {
                Device::BuiltIn { kind, .. } if kind == player => put_sample(&mut old.device, *sample),
                device => *device = device_for(*sample, player),
            }
            old.name.clone_from(name);
            last = Some(old.id);
            continue;
        }
        let Some(id) = patch.add(device_for(*sample, player), true, (24.0, 20.0)) else { break };
        if let Some(part) = patch.part_mut(id) {
            part.name.clone_from(name);
            (part.mix.low, part.mix.high, part.mix.keys) = (key as f32, key as f32, ROOT - key as f32);
        }
        if matches!(how, How::Layer(_)) {
            split_softness(patch, key);
        }
        last = Some(id);
    }
    patch.tidy();
    last
}

const DRUM_KEYS: [(u8, &str); 23] = [
    (35, "Kick 2"),
    (36, "Kick"),
    (37, "Side stick"),
    (38, "Snare"),
    (39, "Clap"),
    (40, "Snare 2"),
    (41, "Low floor tom"),
    (42, "Closed hat"),
    (43, "Floor tom"),
    (44, "Pedal hat"),
    (45, "Low tom"),
    (46, "Open hat"),
    (47, "Low mid tom"),
    (48, "High mid tom"),
    (49, "Crash"),
    (50, "High tom"),
    (51, "Ride"),
    (53, "Ride bell"),
    (55, "Splash"),
    (56, "Cowbell"),
    (57, "Crash 2"),
    (58, "Vibraslap"),
    (59, "Ride 2"),
];

impl App {
    pub fn pad_act(&mut self, act: PadAct) -> Task<Message> {
        match act {
            PadAct::Press(key) => {
                let part = self.open_patch().and_then(|(_, p)| p.parts.iter().find(|p| key_of(p) == Some(key)).map(|p| p.id));
                let Some(id) = part else { return Task::done(Message::Pads(PadAct::Open(How::On(key)))) };
                let is_same = matches!(self.pick, Pick::Part(old) if self.open_patch().and_then(|(_, p)| p.part(old).and_then(key_of)) == Some(key));
                if !is_same {
                    self.pick = Pick::Part(id);
                }
                self.audition(Some(key));
            }
            PadAct::Release => self.audition(None),
            PadAct::Choose(id) => self.pick = Pick::Part(id),
            PadAct::Open(how) => {
                let pick = pick_files("Choose sounds for the pads", "Sound", sample_file::EXTENSIONS);
                return Task::perform(pick, move |paths| Message::Pads(PadAct::Add(paths, how)));
            }
            PadAct::Add(paths, how) => return self.add_pads(paths, how),
            PadAct::Bank(bank) => self.pad_bank = bank.min(BANKS - 1),
            PadAct::Page(on) => self.shows_wires = !on,
            PadAct::Clear => {
                self.pick = Pick::Nothing;
                self.change_patch("Clear the pads", false, |patch| {
                    let pads: Vec<u32> = patch.parts.iter().filter(|p| key_of(p).is_some()).map(|p| p.id).collect();
                    pads.into_iter().for_each(|id| patch.remove(id));
                });
            }
        }
        Task::none()
    }

    fn add_pads(&mut self, paths: Vec<PathBuf>, how: How) -> Task<Message> {
        let Some((owner, _)) = self.open_patch() else { return Task::none() };
        if paths.is_empty() {
            return Task::none();
        }
        let wanted = paths.len();
        let (last, before, after) = self.edit("Add pads", |p| {
            let sounds: Vec<_> = paths.into_iter().map(|path| (player_of(&path), p.add_sample(path))).collect();
            let named = |(player, id)| (id, p.sample(id).map(|s| s.name.clone()).unwrap_or_default(), player);
            let sounds: Vec<_> = sounds.into_iter().map(named).collect();
            let Some(Device::Patch(patch)) = owner.device_mut(p) else { return (None, 0, 0) };
            let before = patch.parts.len();
            (put(patch, &sounds, how), before, patch.parts.len())
        });
        if let Some(id) = last {
            self.pick = Pick::Part(id);
            let key = self.open_patch().and_then(|(_, p)| p.part(id).and_then(key_of));
            self.pad_bank = key.map_or(self.pad_bank, |key| (key.saturating_sub(FIRST) / BANK).min(BANKS - 1));
        }
        if last.is_none() || after - before < wanted && !matches!(how, How::On(_)) {
            self.error("There was no room for all of the sounds");
        }
        self.load_samples(Default::default())
    }

    pub fn pad_names(&self, device: &Device) -> BTreeMap<u8, String> {
        let patch = match device {
            Device::Patch(patch) => patch,
            Device::Plugin(plugin) if plugin.uri.to_lowercase().contains("zestkeys.drums") => {
                return DRUM_KEYS.iter().map(|(key, name)| (*key, name.to_string())).collect();
            }
            _ => return BTreeMap::new(),
        };
        let pads = patch.parts.iter().filter(|p| p.mix.on).filter_map(|p| Some((key_of(p)?, part_title(p))));
        pads.rev().collect()
    }

    fn pad<'a>(&'a self, patch: &'a Patch, key: u8, color: Color) -> Element<'a, Message> {
        let c = colors();
        let layers: Vec<&Part> = patch.parts.iter().filter(|p| key_of(p) == Some(key)).collect();
        let is_picked = matches!(self.pick, Pick::Part(id) if layers.iter().any(|p| p.id == id));
        let is_on = layers.iter().any(|p| p.mix.on);
        let held = self.notes.sounding.is_some_and(|s| s.1 == key) || self.pressed_keys.0 >> key & 1 == 1;
        let back = match (layers.is_empty(), held) {
            (true, _) => c.inset,
            (_, true) => color,
            _ => mix(c.raised, color, if is_on { 0.3 } else { 0.05 }),
        };
        let name = layers.first().map_or("Add a sound".to_string(), |p| part_title(p));
        let words = if held { theme::readable_on(color) } else if layers.is_empty() || !is_on { c.faint } else { c.text };
        let detail = if layers.len() > 1 { format!("{}, {} layers", key_name(key), layers.len()) } else { key_name(key) };
        let body = column![
            container(label(name, TEXT, words).wrapping(iced::widget::text::Wrapping::None)).clip(true).width(Length::Fill),
            space::vertical(),
            label(detail, 10.0, if held { words } else { c.muted }),
        ];
        let style = move |_: &Theme| container::Style {
            background: Some(back.into()),
            border: border(if is_picked { color } else { c.line_soft }, 6.0),
            ..container::Style::default()
        };
        let body = container(body).padding([7, 9]).width(Length::Fill).height(Length::Fill).style(style);
        let pad = iced::widget::mouse_area(body)
            .on_press(Message::Pads(PadAct::Press(key)))
            .on_release(Message::Pads(PadAct::Release))
            .on_exit(Message::Pads(PadAct::Release))
            .interaction(mouse::Interaction::Pointer);
        self.drop_zone(Spot::Pad(key), pad)
    }

    pub fn pads_view<'a>(&'a self, owner: PluginOwner, patch: &'a Patch, color: Color) -> Element<'a, Message> {
        let c = colors();
        let act = |act: PadAct| Some(Message::Pads(act));
        let bank = |i: u8| {
            let name = ["A", "B", "C", "D", "E"][i as usize];
            let from = FIRST + i * BANK;
            let hint = format!("Pads from {} to {}", key_name(from), key_name(from + BANK - 1));
            let look = if self.pad_bank == i { Look::On } else { Look::Raised };
            crate::kit::tip(button(label(name, SMALL, c.text)).padding([4, 9]).style(theme::button_style(look)).on_press(Message::Pads(PadAct::Bank(i))), hint)
        };
        let tools = row![
            row((0..BANKS).map(bank)).spacing(4),
            text_button("Add sounds", Look::Raised, act(PadAct::Open(How::Next))),
            text_button("Clear", Look::Raised, act(PadAct::Clear).filter(|_| patch.parts.iter().any(|p| key_of(p).is_some()))),
            space::horizontal(),
            text_button("Wires", Look::Raised, act(PadAct::Page(false))),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let first = FIRST + self.pad_bank * BANK;
        let line = |from: u8| row((from..from + SIDE as u8).map(|key| self.pad(patch, key, color))).spacing(6).height(Length::Fill);
        let grid = column((0..SIDE as u8).rev().map(|i| line(first + i * SIDE as u8).into())).spacing(6);
        let content = column![tools].spacing(8).padding(iced::Padding { bottom: 10.0, ..Default::default() });
        let picked = match self.pick {
            Pick::Part(id) => patch.part(id),
            _ => None,
        };
        let Some(part) = picked else { return content.push(grid).into() };
        let layers = key_of(part).map(|key| self.layers(patch, key, part.id));
        let settings = column![layers, self.part_settings(owner, part, color)].spacing(8);
        let both = row![container(grid).width(Length::FillPortion(3)), container(settings).width(Length::FillPortion(2))];
        content.push(both.spacing(14)).into()
    }

    fn layers<'a>(&'a self, patch: &'a Patch, key: u8, picked: u32) -> Element<'a, Message> {
        let c = colors();
        let parts = patch.parts.iter().filter(|p| key_of(p) == Some(key));
        let list = parts.map(|p| {
            let range = format!("{:.0} to {:.0}", p.mix.soft, p.mix.loud);
            let look = if p.id == picked { Look::On } else { Look::Raised };
            text_button(range, look, Some(Message::Pads(PadAct::Choose(p.id))))
        });
        let list = scrollable(row(list).spacing(4))
            .direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::hidden()))
            .width(Length::Fill);
        let list = sideways(list);
        row![
            label("Velocity", SMALL, c.muted),
            list,
            icon_button("plus", "Add sounds for other velocities to this pad", Look::Plain, Some(Message::Pads(PadAct::Open(How::Layer(key))))),
            icon_button("folder", "Change the sound", Look::Plain, Some(Message::Pads(PadAct::Open(How::On(key))))),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
    }

    pub fn drop_on_pad(&mut self, key: u8, path: PathBuf) -> Task<Message> {
        self.add_pads(vec![path], How::On(key))
    }

    pub fn patch_page<'a>(&'a self, owner: PluginOwner, patch: &'a Patch, color: Color) -> Element<'a, Message> {
        if patch.pads && !self.shows_wires { self.pads_view(owner, patch, color) } else { self.patch_view(owner, patch, color) }
    }

    pub fn pads_are_open(&self) -> bool {
        !self.shows_wires && self.open_patch().is_some_and(|(_, p)| p.pads)
    }
}

pub fn part_title(part: &Part) -> String {
    if part.name.is_empty() { device_name(&part.device) } else { part.name.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_get_their_own_keys_and_layers_share_the_velocities() {
        let mut patch = Patch::instrument();
        let sound = |n: u64| (SampleId(n), format!("s{n}"), "sampler");
        put(&mut patch, &[sound(1), sound(2), sound(3)], How::Next);
        let keys = |p: &Patch| p.parts.iter().map(|p| (p.mix.low, p.mix.keys)).collect::<Vec<_>>();
        assert_eq!(keys(&patch), [(36.0, 24.0), (37.0, 23.0), (38.0, 22.0)]);
        put(&mut patch, &[sound(4)], How::On(37));
        assert!(patch.parts.len() == 3 && patch.parts[1].name == "s4");
        put(&mut patch, &[sound(5), sound(6)], How::Layer(38));
        let ranges: Vec<_> = patch.parts.iter().filter(|p| key_of(p) == Some(38)).map(|p| (p.mix.soft, p.mix.loud)).collect();
        assert_eq!(ranges, [(0.0, 42.0), (43.0, 84.0), (85.0, 127.0)]);
        put(&mut patch, &[sound(7), sound(8)], How::On(39));
        assert_eq!(patch.parts.iter().filter_map(key_of).collect::<Vec<_>>(), [36, 37, 38, 38, 38, 39, 40]);
    }
}
