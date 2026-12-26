use std::sync::Arc;

use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{checkbox, column, container, row, scrollable, space, text_input};
use iced::{Alignment, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use zeststepper_dsp::instruments::slicer::FIRST_KEY;
use zeststepper_dsp::{DeviceKind, ParamSpec, Scale, device, effects};
use zeststepper_engine::PluginOwner;
use zeststepper_engine::plugins::PluginStatus;
use zeststepper_model::{
    ChannelId, Device, Note, ParamTarget, SampleId, SlotId, TICKS_PER_QUARTER, Tick, TrackId,
};

use crate::app::App;
use crate::insert_view::is_insert;
use crate::kit::{Place, SMALL, Shape, TEXT, chip, choose, control, draw_text, icon_button, knob, label, line, menu_button, text_button, tip};
use crate::message::{EditorAct, Message, Popup};
use crate::notes::key_name;
use crate::params::{self, Param};
use crate::patch_view::target_in;
use crate::samples::{PEAK_FRAMES, Peaks};
use crate::theme::{self, Look, colors, fade, rgb};

const PLUGIN_ROWS: usize = 300;

struct Response {
    behind: Option<Vec<f32>>,
    values: Vec<f32>,
    rate: f32,
    color: Color,
}

impl canvas::Program<Message> for Response {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let mut frame = Frame::new(renderer, bounds.size());
        let size = bounds.size();
        let hertz = |x: f32| 20.0 * 1000f32.powf(x / size.width);
        let y = |db: f32| size.height / 2.0 - db / 24.0 * (size.height / 2.0 - 6.0);
        frame.fill_rectangle(Point::ORIGIN, size, c.inset);
        for db in [-18.0, -12.0, -6.0, 0.0, 6.0, 12.0, 18.0] {
            let color = if db == 0.0 { c.line } else { c.line_soft };
            line(&mut frame, Point::new(0.0, y(db)), Point::new(size.width, y(db)), color, 1.0);
        }
        for (mark, name) in [(50.0, "50"), (100.0, "100"), (500.0, "500"), (1000.0, "1k"), (5000.0, "5k"), (10_000.0, "10k")] {
            let x = (mark / 20.0f32).log(1000.0) * size.width;
            line(&mut frame, Point::new(x, 0.0), Point::new(x, size.height), c.line_soft, 1.0);
            draw_text(&mut frame, name, Point::new(x + 3.0, size.height - 8.0), 10.0, c.faint, Place::Left);
        }
        if let Some(levels) = &self.behind {
            crate::analysis::draw_levels(&mut frame, levels, size, fade(self.color, 0.16));
        }
        let level = |x: f32| y(effects::eq::response(&self.values, hertz(x), self.rate).clamp(-24.0, 24.0));
        let path = Path::new(|b| {
            b.move_to(Point::new(0.0, level(0.0)));
            let mut x = 0.0;
            while x < size.width {
                x += 2.0;
                b.line_to(Point::new(x, level(x)));
            }
        });
        frame.stroke(&path, Stroke::default().with_color(self.color).with_width(2.0));
        vec![frame.into_geometry()]
    }
}

pub struct Wave {
    pub peaks: Arc<Peaks>,
    pub start: f32,
    pub end: f32,
    pub cuts: Vec<f32>,
    pub color: Color,
}

impl canvas::Program<Message> for Wave {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let mut frame = Frame::new(renderer, bounds.size());
        let size = bounds.size();
        frame.fill_rectangle(Point::ORIGIN, size, c.inset);
        let frames = (self.peaks.0.len() * PEAK_FRAMES) as f64;
        let middle = size.height / 2.0;
        let mut x = 0.0;
        while x < size.width {
            let unit = |x: f32| (x / size.width) as f64;
            let (low, high) = self.peaks.between(unit(x) * frames, unit(x + 1.0) * frames);
            let used = (unit(x) as f32) >= self.start && (unit(x) as f32) <= self.end;
            let color = if used { self.color } else { fade(self.color, 0.25) };
            let top = middle - high.min(1.0) * (middle - 3.0);
            let bottom = middle - low.max(-1.0) * (middle - 3.0);
            frame.fill_rectangle(Point::new(x, top), Size::new(1.0, (bottom - top).max(1.0)), color);
            x += 1.0;
        }
        for (number, cut) in self.cuts.iter().enumerate() {
            let x = (cut * size.width).max(1.0);
            line(&mut frame, Point::new(x, 0.0), Point::new(x, size.height), c.text, 1.0);
            let next = self.cuts.get(number + 1).unwrap_or(&1.0) * size.width;
            if next - x > 26.0 {
                draw_text(&mut frame, key_name(FIRST_KEY + number as u8), Point::new(x + 4.0, 9.0), 10.0, c.text, Place::Left);
            }
        }
        vec![frame.into_geometry()]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Named<T>(pub T, pub String);

impl<T> std::fmt::Display for Named<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}

fn named_programs<'a>(id: ChannelId, names: &[(u8, String)], at: Option<u8>) -> Element<'a, Message> {
    let mut options = vec![Named(None, "Choose a preset".to_string())];
    options.extend(names.iter().map(|(program, name)| Named(Some(*program), name.clone())));
    let place = options.iter().position(|o| o.0 == at).unwrap_or(0);
    let step = |to: Option<usize>| to.and_then(|i| options.get(i)?.0).map(|p| Message::Program(id, p));
    let (back, next) = (step(place.checked_sub(1)), step(Some(place + 1)));
    let selected = options.get(place).cloned();
    row![
        icon_button("left", "Previous preset of the plugin", Look::Plain, back),
        choose(options, selected, 180, move |n| n.0.map_or(Message::Nothing, |p| Message::Program(id, p))),
        icon_button("right", "Next preset of the plugin", Look::Plain, next),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .into()
}

pub fn param_cell<'a>(target: ParamTarget, param: Param, color: Color) -> Element<'a, Message> {
    let c = colors();
    let name = label(param.name.clone(), SMALL, c.muted);
    let body: Element<Message> = match param.spec.scale {
        Scale::Choice(names) => {
            let options: Vec<Named<usize>> = names.iter().enumerate().map(|(i, n)| Named(i, n.to_string())).collect();
            let selected = options.get(param.value.round().max(0.0) as usize).cloned();
            let set = move |n: Named<usize>| Message::ParamOnce(target.clone(), n.0 as f32);
            return column![name, choose(options, selected, 128, set)].spacing(8).width(136).align_x(Alignment::Center).into();
        }
        Scale::Toggle => {
            let set = move |on: bool| Message::ParamOnce(target.clone(), if on { 1.0 } else { 0.0 });
            container(checkbox(param.value >= 0.5).on_toggle(set).size(20)).height(44).center_y(44).into()
        }
        _ => {
            let text = param.text();
            return column![name, knob(target, param, 44.0, color), label(text, SMALL, c.text)]
                .spacing(4)
                .width(84)
                .align_x(Alignment::Center)
                .into();
        }
    };
    column![name, body].spacing(4).width(84).align_x(Alignment::Center).into()
}

impl App {
    fn built_in<'a>(&'a self, owner: PluginOwner, kind: &'static DeviceKind, color: Color) -> Element<'a, Message> {
        let listed = |spec: &&ParamSpec| (kind.id, spec.id) != ("soundfont", "sound");
        let cells = kind.params.iter().filter(listed).filter_map(|spec: &ParamSpec| {
            let target = target_in(owner, spec.id);
            let param = self.shown(&target)?;
            Some(param_cell(target, param, color))
        });
        row(cells).spacing(10).wrap().vertical_spacing(16).into()
    }

    fn player_view(&self, channel: ChannelId, color: Color) -> Element<'_, Message> {
        let c = colors();
        let cells = |from: usize, to: usize| {
            params::PLAYER[from..to].iter().filter_map(move |spec| {
                let target = params::channel_mix(channel, spec.id);
                let param = params::get(self.project(), &self.controller.plugins, &target)?;
                Some(param_cell(target, param, color))
            })
        };
        let title = |text: &'static str| label(text, TEXT, c.soft);
        let cells_of = |from, to| row(cells(from, to)).spacing(10);
        let part = |name, from, to| column![title(name), cells_of(from, to)].spacing(8);
        row![part("Rhythm", 0, 1), part("Arpeggiator", 1, 5), part("Echo", 5, 9), part("Keys", 9, 12)].spacing(34).wrap().vertical_spacing(16).into()
    }

    fn slices(&self, id: SampleId, values: &[f32]) -> (Vec<f32>, f64) {
        let (Some(hits), Some(sample)) = (self.samples.hits.get(&id), self.samples.bank.get(&id)) else { return Default::default() };
        let cuts = hits.cuts(values[0], values[1], sample.len());
        (cuts.into_iter().map(|at| at as f32 / sample.len().max(1) as f32).collect(), sample.seconds())
    }

    pub fn write_slices(&mut self, channel: ChannelId) {
        let Some(Device::BuiltIn { kind, sample: Some(id), .. }) = self.project().channel(channel).map(|c| &c.device) else { return };
        let Some(kind) = device(kind).filter(|k| k.id == "slicer") else { return };
        let (cuts, seconds) = self.slices(*id, &self.values(PluginOwner::Channel(channel), kind));
        let beats = (seconds * self.project().bpm / 60.0).round().max(1.0);
        let tick = |part: f32| (part as f64 * beats * TICKS_PER_QUARTER as f64).round() as Tick;
        let ends = cuts.iter().skip(1).copied().chain([1.0]);
        let note = |(number, (from, to)): (usize, (f32, f32))| Note::new(tick(from), (tick(to) - tick(from)).max(1), FIRST_KEY + number as u8);
        let notes: Vec<Note> = cuts.iter().copied().zip(ends).enumerate().map(note).collect();
        let (count, pattern) = (notes.len(), self.pattern);
        self.edit("Write the parts as notes", |p| p.set_notes(pattern, channel, notes));
        self.toast(format!("Wrote {count} notes over {beats:.0} beats"));
    }

    fn values(&self, owner: PluginOwner, kind: &DeviceKind) -> Vec<f32> {
        let value = |spec: &ParamSpec| {
            self.shown(&target_in(owner, spec.id)).map_or(spec.default, |p| p.value)
        };
        kind.params.iter().map(value).collect()
    }

    fn sample_view(&self, owner: PluginOwner, kind: &DeviceKind, sample: Option<SampleId>, color: Color) -> Element<'_, Message> {
        let c = colors();
        let Some(id) = sample else {
            let text = match kind.id {
                "wavetable" | "convolver" => "To use your own sound, choose a sample in the browser and press the button next to it.",
                _ => "Choose a sample in the browser, then press the button to use it in this channel.",
            };
            return container(label(text, TEXT, c.muted))
                .center_x(Length::Fill)
                .padding(24)
                .style(theme::inset)
                .into();
        };
        if let Some(problem) = self.samples.missing.get(&id) {
            return container(label(problem.clone(), TEXT, c.danger)).padding(24).width(Length::Fill).style(theme::inset).into();
        }
        let values = self.values(owner, kind);
        let part = |id: &str, fallback: f32| kind.param(id).map_or(fallback, |i| kind.params[i].to_unit(values[i]));
        let name = self.project().sample(id).map_or(String::new(), |s| s.name.clone());
        let seconds = self.samples.bank.get(&id).map_or(0.0, |s| s.seconds());
        let cuts: Vec<f32> = if kind.id == "slicer" { self.slices(id, &values).0 } else { Vec::new() };
        let wave: Element<Message> = match self.samples.peaks.get(&id) {
            Some(peaks) => {
                let wave = Wave { peaks: peaks.clone(), start: part("start", 0.0), end: part("end", 1.0), cuts, color };
                canvas::Canvas::new(wave).width(Length::Fill).height(90).into()
            }
            None => container(label("Loading", TEXT, c.muted)).center_x(Length::Fill).height(90).into(),
        };
        let mut under = row![label(format!("{name}, {seconds:.2} s"), SMALL, c.muted), space::horizontal()].align_y(Alignment::Center);
        if let (PluginOwner::Channel(channel), "slicer") = (owner, kind.id) {
            under = under.push(text_button("Write the parts as notes", Look::Raised, Some(Message::WriteSlices(channel))));
        }
        under = under.push(text_button("Edit the sound", Look::Raised, Some(Message::Editor(EditorAct::Open(id)))));
        column![wave, under.spacing(6)].spacing(4).into()
    }

    fn font_view(&self, owner: PluginOwner, kind: &DeviceKind, sample: Option<SampleId>) -> Element<'_, Message> {
        let c = colors();
        let Some(id) = sample else {
            let text = match kind.id {
                "sfz" => "Choose an SFZ file in the browser, then press the button to use it in this channel.",
                _ => "Choose a SoundFont (.sf2) in the browser, then press the button to use it in this channel.",
            };
            return container(label(text, TEXT, c.muted)).center_x(Length::Fill).padding(24).style(theme::inset).into();
        };
        if let Some(problem) = self.samples.missing.get(&id) {
            return container(label(problem.clone(), TEXT, c.danger)).padding(24).width(Length::Fill).style(theme::inset).into();
        }
        let Some(font) = self.samples.bank.get(&id).and_then(|s| s.font.as_ref()) else {
            return label("Loading", TEXT, c.muted).into();
        };
        if let Some(patch) = font.patch() {
            let (zones, sounds) = (patch.zones.len(), patch.sounds.len());
            let keys = patch.zones.iter().fold((127, 0), |(low, high), z| (z.keys.0.min(low), z.keys.1.max(high)));
            let text = format!("{}: {zones} zones with {sounds} sounds, {} to {}", font.sounds[0].name, key_name(keys.0), key_name(keys.1));
            return label(text, TEXT, c.soft).into();
        }
        let name = |s: &zeststepper_dsp::font::FontSound| format!("{:03}:{:03}  {}", s.bank, s.program, s.name);
        let sounds: Vec<Named<usize>> = font.sounds.iter().enumerate().map(|(i, s)| Named(i, name(s))).collect();
        let at = (self.values(owner, kind)[0] as usize).min(sounds.len() - 1);
        let chosen = sounds.get(at).cloned();
        let target = target_in(owner, "sound");
        let step = |to: Option<usize>| to.filter(|i| *i < font.sounds.len()).map(|i| Message::ParamOnce(target.clone(), i as f32));
        row![
            label("Sound", SMALL, c.muted),
            icon_button("left", "Previous sound", Look::Plain, step(at.checked_sub(1))),
            choose(sounds, chosen, 300, {
                let target = target.clone();
                move |n| Message::ParamOnce(target.clone(), n.0 as f32)
            }),
            icon_button("right", "Next sound", Look::Plain, step(Some(at + 1))),
            label(format!("{} sounds in {}", font.sounds.len(), self.project().sample(id).map_or("", |s| &s.name)), SMALL, c.muted),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    }

    fn plugin_view(&self, owner: PluginOwner, color: Color) -> Element<'_, Message> {
        let c = colors();
        let Some(plugin) = self.controller.plugins.get(owner) else {
            return label("The plugin is not loaded.", TEXT, c.muted).into();
        };
        let failed = match &plugin.status {
            PluginStatus::Loading => return label("Loading the plugin", TEXT, c.muted).into(),
            PluginStatus::Failed(message) => Some(message.clone()),
            PluginStatus::Ready => None,
        };
        if let Some(message) = failed {
            return column![
                label(message, TEXT, c.danger),
                text_button("Start it again", Look::Raised, Some(Message::RestartPlugin(owner))),
            ]
            .spacing(10)
            .into();
        }
        let words = self.plugin_search.to_lowercase();
        let found: Vec<_> = plugin.params.iter().filter(|p| p.name.to_lowercase().contains(&words)).collect();
        let count = found.len();
        let led = plugin.led().map(|p| p.index);
        let cells = found.into_iter().take(PLUGIN_ROWS).filter_map(|info| {
            let target = target_in(owner, &info.index.to_string());
            let param = self.shown(&target)?;
            let text = plugin.text(info.index).map_or_else(|| param.text(), str::to_string);
            let name = container(label(param.name.clone(), SMALL, c.soft).wrapping(iced::widget::text::Wrapping::None)).clip(true).width(130);
            if led == Some(info.index) {
                let from = label(format!("{text}, follows the song"), SMALL, c.muted).width(178);
                return Some(row![name, from].spacing(8).align_y(Alignment::Center).into());
            }
            let bar = control(target, param, Shape::Bar, Size::new(110.0, 14.0), color);
            Some(row![name, bar, label(text, SMALL, c.text).width(60)].spacing(8).align_y(Alignment::Center).into())
        });
        let window = if plugin.window_open { "Close window" } else { "Open window" };
        let search = text_input("Search the parameters", &self.plugin_search)
            .on_input(Message::PluginSearch)
            .size(TEXT)
            .padding([5, 8])
            .width(220)
            .style(theme::input);
        let mut content = column![
            row![
                text_button(window, Look::Accent, Some(Message::PluginWindow(owner))),
                search,
                label(format!("{count} parameters"), SMALL, c.muted),
                label(format!("{:.1}% load", plugin.load() * 100.0), SMALL, c.muted),
                self.tempo_view(owner),
                self.program_view(owner),
                text_button("Restart", Look::Raised, Some(Message::RestartPlugin(owner))),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(8),
            row(cells).spacing(20).wrap().vertical_spacing(8),
        ]
        .spacing(14);
        if count > PLUGIN_ROWS {
            content = content.push(label(format!("The first {PLUGIN_ROWS} are shown. Search to find the others."), SMALL, c.muted));
        }
        content.into()
    }

    fn tempo_view(&self, owner: PluginOwner) -> Element<'_, Message> {
        let knob = self.controller.plugins.get(owner).and_then(|p| p.tempo_knob());
        let (Some(_), Some(Device::Plugin(plugin))) = (knob, owner.device(self.project())) else { return row![].into() };
        let tick = checkbox(plugin.keeps_time())
            .label("Song tempo")
            .on_toggle(move |on| Message::PluginTempo(owner, on))
            .size(16)
            .text_size(SMALL)
            .spacing(6);
        tip(tick, "The tempo knob of the plugin follows the tempo of the song")
    }

    fn program_view(&self, owner: PluginOwner) -> Element<'_, Message> {
        let PluginOwner::Channel(id) = owner else { return row![].into() };
        let at = self.programs.get(&id).copied();
        let names = self.controller.plugins.get(owner).map_or(&[][..], |p| &p.programs);
        if !names.is_empty() {
            return named_programs(id, names, at);
        }
        let step = |to: Option<u8>| to.filter(|p| *p < 128).map(|p| Message::Program(id, p));
        let text = at.map_or("-".to_string(), |p| (p + 1).to_string());
        let hint = "Presets of the plugin that can be chosen with a MIDI program change";
        row![
            tip(label("Program", SMALL, colors().muted), hint),
            icon_button("left", "Previous program", Look::Plain, step(at.and_then(|p| p.checked_sub(1)))),
            container(label(text, SMALL, colors().text)).center_x(24),
            icon_button("right", "Next program", Look::Plain, step(Some(at.map_or(0, |p| p + 1)))),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
    }

    fn key_input(&self, slot: SlotId, from: Option<TrackId>) -> Element<'_, Message> {
        let none = Named(None, "No key input".to_string());
        let own = self.project().tracks.iter().find(|t| t.slots.iter().any(|s| s.id == slot)).map(|t| t.id);
        let tracks = self.project().tracks.iter().skip(1).filter(|t| Some(t.id) != own);
        let mut options = vec![none];
        options.extend(tracks.map(|t| Named(Some(t.id), format!("Key: {}", t.name))));
        let selected = options.iter().find(|o| o.0 == from).cloned();
        choose(options, selected, 180, move |n| Message::Sidechain(slot, n.0))
    }

    pub fn device_body(&self, owner: PluginOwner, device_: &Device, color: Color) -> Element<'_, Message> {
        let mut body = column![].spacing(16);
        let (kind, sample) = match device_ {
            Device::Plugin(_) => return self.plugin_view(owner, color),
            Device::Patch(_) => return space::vertical().height(0).into(),
            Device::BuiltIn { kind, sample, .. } => (kind, *sample),
        };
        let Some(kind) = device(kind) else {
            return label(format!("This version does not have the device \"{kind}\"."), TEXT, colors().danger).into();
        };
        if kind.id == "eq" {
            let curve = Response { behind: self.levels_behind(owner), values: self.values(owner, kind), rate: self.controller.rate(), color };
            body = body.push(canvas::Canvas::new(curve).width(Length::Fill).height(130));
        }
        if matches!(kind.id, "soundfont" | "sfz") {
            body = body.push(self.font_view(owner, kind, sample));
        } else if zeststepper_dsp::takes_sample(kind.id) {
            body = body.push(self.sample_view(owner, kind, sample, color));
        }
        if let (true, PluginOwner::Slot(slot)) = (is_insert(device_), owner) {
            body = body.push(self.insert_view(slot));
        }
        body.push(self.built_in(owner, kind, color)).into()
    }

    pub fn device_view(&self) -> Element<'_, Message> {
        if let Some(view) = self.sound_clip.and_then(|id| self.clip_view(id)) {
            return view;
        }
        let c = colors();
        let project = self.project();
        let slot = self.slot.and_then(|id| project.slot(id));
        let (owner, device_, title, color) = match (slot, self.current_channel()) {
            (Some(slot), _) => {
                let title = self.owner_title(PluginOwner::Slot(slot.id));
                (PluginOwner::Slot(slot.id), &slot.device, title, c.accent)
            }
            (None, Some(channel)) => {
                let color = rgb(channel.color);
                (PluginOwner::Channel(channel.id), &channel.device, channel.name.clone(), color)
            }
            _ => return container(label("Choose a channel or an effect.", 14.0, c.muted)).center(Length::Fill).into(),
        };
        let kind_name = params::device_name(device_);
        let one_line = iced::widget::text::Wrapping::None;
        let names = row![label(title, 15.0, c.text).wrapping(one_line), label(kind_name, TEXT, c.muted).wrapping(one_line)];
        let mut head = row![container(names.spacing(10).align_y(Alignment::Center)).clip(true).width(Length::Fill)]
            .spacing(10)
            .align_y(Alignment::Center);
        head = head.push(menu_button(chip("song", "Presets"), "", move |at| Message::OpenPopup(Popup::Presets(owner), at)));
        match (slot, self.current_channel()) {
            (Some(slot), _) => {
                let has_key = match &slot.device {
                    Device::BuiltIn { kind, .. } => device(kind).is_some_and(|d| d.has_key_input),
                    Device::Plugin(p) => p.info["audio_inputs"].as_u64().or(self.inputs_of(p)).is_some_and(|n| n > 2),
                    Device::Patch(_) => false,
                };
                if has_key {
                    head = head.push(self.key_input(slot.id, slot.sidechain));
                }
                let pattern = self.current_pattern();
                let look = if slot.only_in.contains(&pattern.id) { Look::On } else { Look::Raised };
                let only = text_button(format!("Only in {}", pattern.name), look, Some(Message::LimitSlot(slot.id, pattern.id)));
                let hint = self.limit_text(slot).unwrap_or_else(|| "Works in every pattern".into());
                head = head
                    .push(tip(only, hint))
                    .push(icon_button("power", "Switch on or off", if slot.enabled { Look::On } else { Look::Plain }, Some(Message::ToggleSlot(slot.id))))
                    .push(icon_button("trash", "Remove the effect", Look::Plain, Some(Message::RemoveSlot(slot.id))));
            }
            (None, Some(channel)) => {
                let id = channel.id;
                let page = |name: &'static str, on: bool| {
                    text_button(name, if self.playing_page == on { Look::On } else { Look::Raised }, Some(Message::PlayingPage(on)))
                };
                head = head
                    .push(page("Sound", false))
                    .push(page("Playing", true))
                    .push(menu_button(chip("refresh", "Change"), "Change the instrument", move |at| Message::OpenPopup(Popup::ReplaceInstrument(id), at)))
                    .push(icon_button("keys", "Open the notes", Look::Plain, Some(Message::OpenNotes(id))));
            }
            _ => {}
        }
        let beside = self.is_beside(self.slot).then(|| container(self.effects_strip()).padding(iced::Padding { bottom: 8.0, ..Default::default() }));
        if let Device::Patch(patch) = device_
            && (!self.playing_page || slot.is_some())
        {
            return column![container(head).padding([8, 0]), beside, self.patch_page(owner, patch, color)].spacing(4).padding([0, 12]).into();
        }
        let mut body = column![].spacing(16);
        if let (PluginOwner::Channel(id), true) = (owner, self.playing_page) {
            body = body.push(self.player_view(id, color));
        }
        if !self.playing_page || slot.is_some() {
            body = body.push(self.device_body(owner, device_, color));
        }
        let list = scrollable(container(body).padding(iced::Padding { right: 14.0, bottom: 14.0, ..Default::default() }).width(Length::Fill))
            .style(theme::scroll)
            .height(Length::Fill);
        column![container(head).padding([8, 0]), beside, list].spacing(4).padding([0, 12]).into()
    }

    fn inputs_of(&self, plugin: &zeststepper_model::PluginRef) -> Option<u64> {
        let entry = self.catalog.iter().find(|e| e.key.format == plugin.format && e.key.uri == plugin.uri)?;
        Some(entry.audio_inputs as u64)
    }
}
