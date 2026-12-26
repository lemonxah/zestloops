use std::ops::Range;

use std::sync::Arc;

use iced::widget::canvas::{self, Frame, Geometry};
use iced::widget::{button, column, container, row, scrollable, space};
use iced::keyboard::{self, Modifiers};
use iced::{Alignment, Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};
use zeststepper_model::note_tools::Property;
use zeststepper_model::{Channel, ChannelId, Pattern, TICKS_PER_STEP};

use crate::app::{App, MeterKey};
use crate::drag::Spot;
use crate::kit::{
    SMALL, TEXT, choose, icon_button, knob, label, letter, line, menu_button, meter, press_at, rounded, scroll_lines, text_button, tip,
};
use crate::layer::{Layers, fingerprint};
use crate::message::{Message, Popup};
use crate::params;
use crate::scroll_bar::ScrollBar;
use crate::theme::{self, Look, colors, fade, mix, rgb};

const ROW: f32 = 36.0;
const STEP: f32 = 24.0;
const GRAPH: f32 = 70.0;
const HEADS: f32 = 318.0;

pub struct Steps {
    pub rows: Vec<(ChannelId, Color, bool, bool)>,
    pub pattern: Arc<Pattern>,
    pub per_beat: usize,
    pub playing: Option<usize>,
    pub graph: Option<(ChannelId, Property)>,
    pub from: f32,
    pub revision: u64,
}

#[derive(Default)]
pub struct StepsState {
    paint: Option<(bool, ChannelId, usize)>,
    graph: bool,
    modifiers: Modifiers,
    layers: Layers,
}

impl Steps {
    fn height(&self) -> f32 {
        self.rows.len() as f32 * ROW + if self.graph.is_some() { GRAPH } else { 0.0 }
    }

    fn wide(&self) -> f32 {
        self.pattern.steps as f32 * STEP
    }

    fn start(&self, width: f32) -> f32 {
        self.from.clamp(0.0, (self.wide() - width).max(0.0))
    }

    fn seen(&self, width: f32) -> Range<usize> {
        let start = self.start(width);
        (start / STEP) as usize..self.pattern.steps.min(((start + width) / STEP).ceil() as usize)
    }

    fn step(&self, x: f32) -> Option<usize> {
        let step = (x / STEP).floor();
        (step >= 0.0 && (step as usize) < self.pattern.steps).then_some(step as usize)
    }

    fn cell(&self, at: Point) -> Option<(ChannelId, usize, bool)> {
        let (id, _, steps_only, _) = self.rows.get((at.y / ROW) as usize)?;
        Some((*id, self.step(at.x)? % self.pattern.repeat_of(*id), *steps_only))
    }

    fn value(&self, at: Point) -> Option<Message> {
        let (channel, _) = self.graph?;
        let top = self.rows.len() as f32 * ROW;
        let value = (1.0 - (at.y - top - 6.0) / (GRAPH - 12.0)).clamp(0.0, 1.0);
        let step = self.step(at.x)?;
        self.pattern.step(channel, step)?;
        Some(Message::StepValue(channel, step, value))
    }

    fn draw_steps(&self, frame: &mut Frame, y: f32, id: ChannelId, color: Color, quiet: bool, seen: Range<usize>) {
        let c = colors();
        let repeat = self.pattern.repeat_of(id);
        for step in seen {
            let at = Point::new(step as f32 * STEP + 2.0, y + 5.0);
            let size = Size::new(STEP - 4.0, ROW - 10.0);
            let strong = (step / self.per_beat).is_multiple_of(2);
            let empty = if strong { mix(c.raised, c.text, 0.10) } else { mix(c.raised, c.canvas, 0.25) };
            let is_echo = step >= repeat;
            let note = self.pattern.step(id, step % repeat);
            let empty = if is_echo { mix(empty, c.canvas, 0.3) } else { empty };
            let quiet = quiet || is_echo || note.is_some_and(|n| n.mute);
            let full = if quiet { mix(color, c.inset, 0.6) } else { color };
            let fill = note.map_or(empty, |n| mix(empty, full, 0.35 + 0.65 * n.velocity));
            rounded(frame, at, size, 4.0, fill);
        }
    }

    fn draw_notes(&self, frame: &mut Frame, y: f32, id: ChannelId, color: Color) {
        let c = colors();
        let width = self.wide();
        rounded(frame, Point::new(2.0, y + 4.0), Size::new(width - 4.0, ROW - 8.0), 4.0, mix(c.inset, color, 0.12));
        let notes = self.pattern.played(id);
        let (Some(low), Some(high)) = (notes.iter().map(|n| n.key).min(), notes.iter().map(|n| n.key).max()) else { return };
        let span = (high - low).max(4) as f32;
        for note in &notes {
            let x = note.start as f32 / TICKS_PER_STEP as f32 * STEP + 2.0;
            let wide = (note.length as f32 / TICKS_PER_STEP as f32 * STEP - 1.0).max(2.0);
            let top = y + 7.0 + (high - note.key) as f32 / span * (ROW - 18.0);
            frame.fill_rectangle(Point::new(x, top), Size::new(wide.min(width - x), 3.0), color);
        }
    }

    fn draw_graph(&self, frame: &mut Frame, id: ChannelId, property: Property, seen: Range<usize>) {
        let c = colors();
        let top = self.rows.len() as f32 * ROW;
        let color = self.rows.iter().find(|r| r.0 == id).map_or(c.accent, |r| r.1);
        frame.fill_rectangle(Point::new(0.0, top), Size::new(self.wide(), GRAPH), c.inset);
        line(frame, Point::new(0.0, top), Point::new(self.wide(), top), c.line, 1.0);
        for step in seen {
            if let Some(note) = self.pattern.step(id, step) {
                let y = |unit: f32| top + GRAPH - 6.0 - unit * (GRAPH - 12.0);
                let (value, centre) = (y(property.get(note)), y(property.centre()));
                let at = Point::new(step as f32 * STEP + 4.0, value.min(centre));
                rounded(frame, at, Size::new(STEP - 8.0, (value - centre).abs().max(2.0)), 3.0, color);
            }
        }
    }
}

impl canvas::Program<Message> for Steps {
    type State = StepsState;

    fn update(
        &self,
        state: &mut StepsState,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let send = |message: Message| canvas::Action::publish(message).and_capture();
        let start = self.start(bounds.width);
        let position = || cursor.position_in(bounds).map(|at| Point::new(at.x + start, at.y));
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
                None
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                cursor.position_in(bounds)?;
                let (x, y) = scroll_lines(delta);
                let by = if x == 0.0 && state.modifiers.shift() { y } else { x };
                let to = (start - by * 60.0).clamp(0.0, (self.wide() - bounds.width).max(0.0));
                (by != 0.0).then(|| send(Message::RackScroll(to as f64)))
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let at = position()?;
                let left = *button == mouse::Button::Left;
                if !left && *button != mouse::Button::Right {
                    return None;
                }
                if at.y >= self.rows.len() as f32 * ROW {
                    state.graph = left;
                    return Some(self.value(at).filter(|_| left).map_or_else(canvas::Action::capture, send));
                }
                let (channel, step, steps_only) = self.cell(at)?;
                if !steps_only {
                    return Some(send(Message::OpenNotes(channel)));
                }
                let on = left && self.pattern.step(channel, step).is_none();
                state.paint = Some((on, channel, step));
                Some(send(Message::Step(channel, step, on)))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let at = position()?;
                if state.graph {
                    return self.value(at).map(send);
                }
                let (on, last_channel, last_step) = state.paint?;
                let (channel, step, steps_only) = self.cell(at)?;
                if !steps_only || (channel, step) == (last_channel, last_step) {
                    return None;
                }
                state.paint = Some((on, channel, step));
                let from = if channel == last_channel { last_step } else { step };
                Some(send(Message::StepRange(channel, from, step, on)))
            }
            Event::Mouse(mouse::Event::ButtonReleased(_)) => {
                let was = state.paint.take().is_some() | std::mem::take(&mut state.graph);
                was.then(|| send(Message::StepsDone))
            }
            _ => None,
        }
    }

    fn draw(&self, state: &StepsState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let size = bounds.size();
        let rows: Vec<_> = self.rows.iter().map(|r| (r.0, r.1.into_rgba8(), r.2, r.3)).collect();
        let start = self.start(size.width);
        let look = (c.accent.into_rgba8(), c.canvas.into_rgba8());
        let key = fingerprint((self.revision, rows, self.per_beat, self.graph, start.to_bits(), look));
        let grid = |frame: &mut Frame| {
            frame.translate(Vector::new(-start, 0.0));
            for (i, (id, color, steps_only, quiet)) in self.rows.iter().enumerate() {
                let y = i as f32 * ROW;
                if *steps_only {
                    self.draw_steps(frame, y, *id, *color, *quiet, self.seen(size.width));
                } else {
                    self.draw_notes(frame, y, *id, *color);
                }
            }
            if let Some((id, property)) = self.graph {
                self.draw_graph(frame, id, property, self.seen(size.width));
            }
        };
        let mut drawn = state.layers.draw(key, renderer, size, &[&grid]);
        let mut frame = Frame::new(renderer, size);
        if let Some(step) = self.playing {
            let at = Point::new(step as f32 * STEP - start, 0.0);
            frame.fill_rectangle(at, Size::new(STEP, self.rows.len() as f32 * ROW), fade(c.text, 0.10));
        }
        drawn.push(frame.into_geometry());
        drawn
    }

    fn mouse_interaction(&self, _: &StepsState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        match cursor.position_in(bounds) {
            Some(at) if at.y >= self.rows.len() as f32 * ROW => mouse::Interaction::ResizingVertically,
            Some(_) => mouse::Interaction::Pointer,
            None => mouse::Interaction::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct StepCount(usize);

impl std::fmt::Display for StepCount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} steps", self.0)
    }
}

impl App {
    fn channel_head<'a>(&'a self, channel: &'a Channel) -> Element<'a, Message> {
        let c = colors();
        let color = rgb(channel.color);
        let selected = self.channel == Some(channel.id);
        let project = self.project();
        let id = channel.id;
        let get = |param: &str| {
            let target = params::channel_mix(id, param);
            self.shown(&target).map(|p| (target, p))
        };
        let dial = |param: &str| match get(param) {
            Some((target, param)) => knob(target, param, 24.0, color),
            None => space::horizontal().width(24).into(),
        };
        let name = container(label(&channel.name, TEXT, if selected { c.text } else { c.soft }).wrapping(iced::widget::text::Wrapping::None))
            .clip(true)
            .width(Length::Fill);
        let style = move |_: &Theme, status: button::Status| button::Style {
            background: Some((if selected { mix(c.raised, color, 0.28) } else if status == button::Status::Hovered { c.hover } else { c.raised }).into()),
            text_color: c.text,
            border: theme::border(if selected { color } else { c.line }, 5.0),
            ..button::Style::default()
        };
        let name = button(row![name].align_y(Alignment::Center)).padding([5, 8]).width(130).style(style).on_press(Message::Channel(id));
        let name = press_at(name).right(move |at| Message::OpenPopup(Popup::Channel(id), at));
        let track = project.tracks.iter().position(|t| t.id == channel.track).unwrap_or(0);
        let route = if track == 0 { "M".to_string() } else { track.to_string() };
        let track_name = project.track(channel.track).map_or("", |t| t.name.as_str());
        let route = tip(
            button(container(label(route, SMALL, c.soft)).center(Length::Fill))
                .width(26)
                .height(22)
                .padding(0)
                .style(theme::button_style(Look::Raised))
                .on_press(Message::ShowTrack(channel.track)),
            format!("Mixer track: {track_name}"),
        );
        let head = row![
            letter("M", "Mute", channel.mute, c.warm, Message::MuteChannel(id)),
            letter("S", "Solo", channel.solo, c.accent, Message::SoloChannel(id)),
            dial("pan"),
            dial("volume"),
            name,
            route,
            icon_button("knob", "Open the instrument", Look::Plain, Some(Message::OpenChannel(id))),
            meter(self.level(MeterKey::Channel(id)), 6, 22),
        ]
        .spacing(5)
        .height(ROW)
        .align_y(Alignment::Center);
        self.drop_zone(Spot::Channel(id), head)
    }

    fn channel_tools<'a>(&'a self, channel: &'a Channel) -> Element<'a, Message> {
        let c = colors();
        let (id, color) = (channel.id, rgb(channel.color));
        let target = params::channel_mix(id, "swing");
        let swing: Element<Message> = match self.shown(&target) {
            Some(param) => knob(target, param, 22.0, color),
            None => space::horizontal().width(0).into(),
        };
        let swing = tip(
            row![label("Swing share", SMALL, c.muted), swing].spacing(6).align_y(Alignment::Center),
            format!("How much of the song's swing {} takes", channel.name),
        );
        let values = if self.current_pattern().is_steps_only(id) {
            let (name, tint) = self.rack_graph.map_or(("Step values", c.text), |p| (p.name(), c.accent));
            menu_button(label(name, SMALL, tint).into(), "Velocity, pan and other values of each step", |at| {
                Message::OpenPopup(Popup::NoteProperty(true), at)
            })
        } else {
            tip(text_button("Open notes", Look::Raised, Some(Message::OpenNotes(id))), "This channel has written notes. Their values are below the notes")
        };
        let name = label(channel.name.clone(), SMALL, color).wrapping(iced::widget::text::Wrapping::None);
        let style = move |_: &Theme| container::Style {
            background: Some(mix(c.panel, color, 0.12).into()),
            border: theme::border(mix(c.line, color, 0.5), 6.0),
            ..container::Style::default()
        };
        container(row![name, swing, values].spacing(10).align_y(Alignment::Center)).padding([0, 8]).center_y(34).style(style).into()
    }

    pub fn rack_view(&self) -> Element<'_, Message> {
        let c = colors();
        let project = self.project();
        let pattern = self.current_pattern();
        let solo = project.channels.iter().any(|c| c.solo);
        let shown = || project.channels.iter().filter(|c| self.in_group(&c.group));
        let rows = shown().map(|ch| {
            (ch.id, rgb(ch.color), pattern.is_steps_only(ch.id), ch.mute || (solo && !ch.solo))
        });
        let steps = Steps {
            rows: rows.collect(),
            pattern: pattern.clone(),
            per_beat: (project.meter.ticks_per_beat() / TICKS_PER_STEP).max(1) as usize,
            playing: self.pattern_tick().filter(|_| self.is_playing()).map(|t| (t / TICKS_PER_STEP as f64) as usize),
            graph: self.channel.filter(|id| pattern.is_steps_only(*id)).zip(self.rack_graph),
            from: self.rack_from as f32,
            revision: fingerprint((self.history.revision(), pattern.id)),
        };
        let along = ScrollBar {
            from: self.rack_from.min(steps.wide() as f64),
            per_pixel: 1.0,
            whole: steps.wide() as f64,
            room: 0.0,
            inset: HEADS + 8.0,
            to: Message::RackScroll,
        };
        let height = steps.height();
        let heads = column(shown().map(|channel| self.channel_head(channel)));
        let grid = canvas::Canvas::new(steps).width(Length::Fill).height(height);
        let add = menu_button(crate::kit::chip("plus", "Add channel"), "Add an instrument", |at| {
            Message::OpenPopup(Popup::AddInstrument, at)
        });
        let body = scrollable(column![
            container(row![container(heads).width(HEADS), grid].spacing(8)).padding(iced::Padding { right: 12.0, ..Default::default() }),
            container(add).padding([8, 0]),
        ])
        .style(theme::scroll)
        .height(Length::Fill);
        let mut counts = vec![8, 12, 16, 24, 32, 48, 64, 96, 128, 256, 512];
        if !counts.contains(&pattern.steps) {
            counts.push(pattern.steps);
            counts.sort_unstable();
        }
        let counts: Vec<StepCount> = counts.into_iter().map(StepCount).collect();
        let swing = params::target(zeststepper_model::ParamOwner::Project, "swing");
        let swing_knob: Element<Message> = match params::get(project, &self.controller.plugins, &swing) {
            Some(param) => knob(swing, param, 22.0, c.accent),
            None => space::horizontal().into(),
        };
        let names = self.groups();
        let groups: Element<Message> = if names.is_empty() {
            space::horizontal().width(0).into()
        } else {
            let all = "All groups".to_string();
            let chosen = self.rack_group.clone().unwrap_or_else(|| all.clone());
            let options: Vec<String> = std::iter::once(all.clone()).chain(names).collect();
            choose(options, Some(chosen), 130, move |g| Message::ShowGroup((g != all).then_some(g)))
        };
        let place = project.patterns.iter().position(|p| p.id == pattern.id).unwrap_or(0) + 1;
        let length = row![
            label(format!("{} ({place} of {})", pattern.name, project.patterns.len()), TEXT, c.text),
            tip(choose(counts, Some(StepCount(pattern.steps)), 104, |s| Message::PatternSteps(s.0)), "Length of this pattern"),
        ];
        let swing = tip(row![label("Song swing", SMALL, c.muted), swing_knob].spacing(6).align_y(Alignment::Center), "Swing of all channels");
        let bar = row![length.spacing(8).align_y(Alignment::Center), swing, groups]
            .extend(self.current_channel().map(|channel| self.channel_tools(channel)))
            .spacing(14)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(6);
        let body = self.drop_zone(Spot::Rack, container(body).padding([0, 10]).width(Length::Fill));
        column![
            container(bar).padding([6, 10]).width(Length::Fill),
            container(self.effects_strip()).padding(iced::Padding { left: 10.0, right: 10.0, bottom: 6.0, top: 0.0 }),
            body,
            container(along.view()).padding(iced::Padding { left: 10.0, right: 22.0, ..Default::default() }),
        ]
        .into()
    }

    pub fn set_step_value(&mut self, channel: ChannelId, step: usize, value: f32) {
        let pattern = self.pattern;
        let Some(property) = self.rack_graph else { return };
        self.drag_edit("step value", &format!("Change {}", property.name().to_lowercase()), |p| {
            let mut notes = p.pattern(pattern).map(|p| p.notes_of(channel).to_vec()).unwrap_or_default();
            for note in notes.iter_mut().filter(|n| n.step_index() == step) {
                property.set(note, value);
            }
            p.set_notes(pattern, channel, notes);
        });
    }
}
