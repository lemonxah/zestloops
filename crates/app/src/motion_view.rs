use std::sync::Arc;

use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{column, container, row, scrollable, space};
use iced::{Alignment, Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};
use zestloops_dsp::ParamSpec;
use zestloops_model::{Automation, ChannelId, Clip, ClipSource, Curve, Modulator, NoteValue, ParamOwner, Source, TICKS_PER_STEP, Tick, TrackId, Wave};

use crate::app::App;
use crate::automate::Goal;
use crate::device_view::{Named, param_cell};
use crate::kit::{Presses, SMALL, TEXT, chip, choose, icon_button, label, line, menu_button, rounded, text_button};
use crate::message::{Message, MotionAct, Popup, SongAct};
use crate::params;
use crate::theme::{self, Look, colors, fade, rgb};

pub const MOTION_LIST: &str = "motion-list";

struct Shape {
    wave: Wave,
    phase: f32,
    skew: f32,
    depth: f32,
    color: Color,
}

impl canvas::Program<Message> for Shape {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let size = bounds.size();
        let mut frame = Frame::new(renderer, size);
        rounded(&mut frame, Point::ORIGIN, size, 4.0, c.inset);
        let middle = size.height / 2.0;
        line(&mut frame, Point::new(0.0, middle), Point::new(size.width, middle), c.line, 1.0);
        let at = |x: f32| {
            let value = self.wave.at((x / size.width * 2.0 + self.phase) as f64, self.skew) * self.depth;
            Point::new(x, middle - value.clamp(-1.0, 1.0) * (middle - 4.0))
        };
        let path = Path::new(|b| {
            b.move_to(at(0.0));
            (1..=size.width as usize).for_each(|x| b.line_to(at(x as f32)));
        });
        frame.stroke(&path, Stroke::default().with_color(self.color).with_width(1.6));
        vec![frame.into_geometry()]
    }
}

pub struct Bends {
    pub automation: Arc<Automation>,
    pub spec: ParamSpec,
    pub length: Tick,
    pub grid: Tick,
    pub playhead: Option<f64>,
    pub color: Color,
    pub dots: bool,
}

#[derive(Debug, Clone, Copy, Default)]
enum Drag {
    #[default]
    None,
    Point(usize),
    Bend { index: usize, y: f32, amount: f32 },
}

#[derive(Default)]
pub struct BendsState {
    drag: Drag,
    presses: Presses,
}

impl Bends {
    fn place(&self, size: Size, tick: f64, value: f32) -> Point {
        let unit = self.spec.to_unit(value);
        Point::new((tick / self.length.max(1) as f64) as f32 * size.width, 6.0 + (1.0 - unit) * (size.height - 12.0))
    }

    fn value(&self, size: Size, y: f32) -> f32 {
        self.spec.from_unit(1.0 - (y - 6.0) / (size.height - 12.0))
    }

    fn tick(&self, size: Size, x: f32) -> Tick {
        let tick = (x / size.width).clamp(0.0, 1.0) as f64 * self.length as f64;
        ((tick / self.grid as f64).round() * self.grid as f64) as Tick
    }

    fn is_crowded(&self, size: Size) -> bool {
        self.automation.is_dense(10.0 * self.length as f64 / size.width as f64)
    }

    fn point_under(&self, size: Size, at: Point) -> Option<usize> {
        if self.is_crowded(size) {
            return None;
        }
        self.automation.points.iter().position(|p| self.place(size, p.tick as f64, p.value).distance(at) < 8.0)
    }

    fn middle(&self, size: Size, index: usize) -> Option<Point> {
        let points = &self.automation.points;
        let (a, b) = (points.get(index)?, points.get(index + 1)?);
        let tick = (a.tick + b.tick) as f64 / 2.0;
        let at = self.place(size, tick, self.automation.value_at(tick));
        let wide = self.place(size, b.tick as f64, 0.0).x - self.place(size, a.tick as f64, 0.0).x > 26.0;
        (wide && a.value != b.value).then_some(at)
    }

    fn press(&self, state: &mut BendsState, size: Size, at: Point) -> Option<MotionAct> {
        let again = state.presses.is_double(at);
        if let Some(index) = self.point_under(size, at) {
            state.drag = Drag::Point(index);
            return None;
        }
        let points = &self.automation.points;
        if let Some(index) = (0..points.len()).find(|i| self.middle(size, *i).is_some_and(|m| m.distance(at) < 7.0)) {
            let amount = if let Curve::Bend(amount) = points[index].curve { amount } else { 0.0 };
            state.drag = Drag::Bend { index, y: at.y, amount };
            return None;
        }
        if !again {
            return None;
        }
        let tick = self.tick(size, at.x);
        let mut points = points.clone();
        let index = points.partition_point(|p| p.tick <= tick);
        points.insert(index, zestloops_model::Point { tick, value: self.value(size, at.y), curve: Curve::Linear });
        state.drag = Drag::Point(index);
        Some(MotionAct::Points(self.automation.id, points))
    }

    fn moved(&self, drag: Drag, size: Size, at: Point) -> Option<MotionAct> {
        let mut points = self.automation.points.clone();
        match drag {
            Drag::None => return None,
            Drag::Point(index) => {
                let low = index.checked_sub(1).map_or(0, |i| points[i].tick + 1);
                let high = points.get(index + 1).map_or(self.length, |p| p.tick.saturating_sub(1)).max(low);
                let point = points.get_mut(index)?;
                point.tick = self.tick(size, at.x).clamp(low, high);
                point.value = self.value(size, at.y);
            }
            Drag::Bend { index, y, amount } => {
                let rises = self.spec.to_unit(points.get(index + 1)?.value) > self.spec.to_unit(points[index].value);
                let bend = (amount + (at.y - y) / 60.0 * if rises { 1.0 } else { -1.0 }).clamp(-1.0, 1.0);
                points[index].curve = if bend.abs() < 0.03 { Curve::Linear } else { Curve::Bend(bend) };
            }
        }
        Some(MotionAct::Points(self.automation.id, points))
    }
}

impl canvas::Program<Message> for Bends {
    type State = BendsState;

    fn update(
        &self,
        state: &mut BendsState,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let send = |act: MotionAct| canvas::Action::publish(Message::Motion(act)).and_capture();
        let size = bounds.size();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(bounds)?;
                Some(self.press(state, size, at).map_or_else(canvas::Action::capture, send))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                let index = self.point_under(size, cursor.position_in(bounds)?)?;
                let mut points = self.automation.points.clone();
                if points.len() < 2 {
                    return None;
                }
                points.remove(index);
                Some(send(MotionAct::Points(self.automation.id, points)))
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                self.moved(state.drag, size, *position - Vector::new(bounds.x, bounds.y)).map(send)
            }
            Event::Mouse(mouse::Event::ButtonReleased(_)) => {
                let was = !matches!(std::mem::take(&mut state.drag), Drag::None);
                was.then(|| send(MotionAct::Done))
            }
            _ => None,
        }
    }

    fn draw(&self, _: &BendsState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let size = bounds.size();
        let mut frame = Frame::new(renderer, size);
        rounded(&mut frame, Point::ORIGIN, size, 4.0, c.inset);
        let steps = self.length / TICKS_PER_STEP;
        for step in 1..steps {
            let x = step as f32 / steps as f32 * size.width;
            let color = if step % 16 == 0 { c.line } else if step % 4 == 0 { c.line_soft } else { fade(c.line_soft, 0.45) };
            line(&mut frame, Point::new(x, 0.0), Point::new(x, size.height), color, 1.0);
        }
        let at = |x: f32| {
            let tick = (x / size.width) as f64 * self.length as f64;
            self.place(size, tick, self.automation.value_at(tick))
        };
        let path = Path::new(|b| {
            b.move_to(at(0.0));
            (1..=(size.width / 2.0) as usize).for_each(|x| b.line_to(at(x as f32 * 2.0)));
        });
        frame.stroke(&path, Stroke::default().with_color(self.color).with_width(1.8));
        for (index, point) in self.automation.points.iter().enumerate().filter(|_| self.dots && !self.is_crowded(size)) {
            let at = self.place(size, point.tick as f64, point.value);
            frame.fill(&Path::circle(at, 4.5), self.color);
            frame.fill(&Path::circle(at, 2.2), c.inset);
            if let Some(middle) = self.middle(size, index) {
                frame.stroke(&Path::circle(middle, 3.2), Stroke::default().with_color(fade(self.color, 0.8)).with_width(1.0));
            }
        }
        if let Some(tick) = self.playhead {
            let x = (tick / self.length.max(1) as f64) as f32 * size.width;
            line(&mut frame, Point::new(x, 0.0), Point::new(x, size.height), c.accent, 1.5);
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, state: &BendsState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        match cursor.position_in(bounds) {
            Some(_) if !matches!(state.drag, Drag::None) => mouse::Interaction::Grabbing,
            Some(at) if self.point_under(bounds.size(), at).is_some() => mouse::Interaction::Grab,
            Some(_) => mouse::Interaction::Crosshair,
            None => mouse::Interaction::default(),
        }
    }
}

impl App {
    fn modulator_row<'a>(&'a self, modulator: &'a Modulator) -> Element<'a, Message> {
        let c = colors();
        let id = modulator.id;
        let project = self.project();
        let color = match modulator.target.owner {
            ParamOwner::Channel(id) | ParamOwner::ChannelMix(id) => project.channel(id).map(|ch| rgb(ch.color)),
            ParamOwner::Track(id) => project.track(id).map(|t| rgb(t.color)),
            _ => None,
        }
        .unwrap_or(c.accent);
        let param = params::get(project, &self.controller.plugins, &modulator.target);
        let act = |act: MotionAct| Message::Motion(act);
        let cell = |name: &str| {
            let target = params::target(ParamOwner::Modulator(id), name);
            params::get(project, &self.controller.plugins, &target).map(|p| param_cell(target, p, color))
        };
        let first = project.tracks.iter().skip(1).map(|t| t.id).next().unwrap_or(project.master().id);
        let follow = |track: TrackId| Source::Follow { track, attack: 0.005, release: 0.15 };
        let own = match modulator.target.owner {
            ParamOwner::Channel(id) | ParamOwner::ChannelMix(id) => Some(id),
            _ => project.channels.first().map(|c| c.id),
        };
        let mut sources = vec![(Source::LFO, "Low-frequency wave"), (follow(first), "Level of a track")];
        sources.extend(own.map(|channel| (Source::Note { channel, value: NoteValue::X, glide: 0.0 }, "Last note of a channel")));
        let kinds: Vec<_> = sources.iter().enumerate().map(|(at, s)| Named(at, s.1.to_string())).collect();
        let is_kind = |s: &Source| std::mem::discriminant(s) == std::mem::discriminant(&modulator.source);
        let chosen = sources.iter().position(|s| is_kind(&s.0)).map(|at| kinds[at].clone());
        let kind = choose(kinds, chosen, 160, move |k| act(MotionAct::Source(id, sources[k.0].0)));
        let name = column![
            label(params::owner_name(project, &modulator.target), TEXT, c.text),
            label(param.map_or_else(|| "Missing".into(), |p| p.name), SMALL, c.muted),
            kind,
        ]
        .spacing(4)
        .width(170);
        let mut cells = row![].spacing(8).align_y(Alignment::Start);
        match modulator.source {
            Source::Lfo { wave, phase, skew, .. } => {
                let shape = Shape { wave, phase, skew, depth: modulator.depth, color };
                cells = cells.push(canvas::Canvas::new(shape).width(150).height(72));
                for name in ["wave", "quarters", "phase", "skew"] {
                    cells = cells.push(cell(name));
                }
            }
            Source::Follow { track, attack, release } => {
                let tracks: Vec<Named<TrackId>> = project.tracks.iter().map(|t| Named(t.id, t.name.clone())).collect();
                let chosen = tracks.iter().find(|t| t.0 == track).cloned();
                let pick = choose(tracks, chosen, 150, move |t| {
                    act(MotionAct::Source(id, Source::Follow { track: t.0, attack, release }))
                });
                cells = cells.push(column![label("Mixer track", SMALL, c.muted), pick].spacing(8).width(160));
                for name in ["attack", "release"] {
                    cells = cells.push(cell(name));
                }
            }
            Source::Note { channel, value, glide } => {
                let channels: Vec<Named<ChannelId>> = project.channels.iter().map(|c| Named(c.id, c.name.clone())).collect();
                let chosen = channels.iter().find(|c| c.0 == channel).cloned();
                let pick = choose(channels, chosen, 150, move |c| {
                    act(MotionAct::Source(id, Source::Note { channel: c.0, value, glide }))
                });
                cells = cells.push(column![label("Channel", SMALL, c.muted), pick].spacing(8).width(160));
                let values: Vec<_> = NoteValue::ALL.iter().map(|v| Named(*v, v.name().to_string())).collect();
                let chosen = values.iter().find(|v| v.0 == value).cloned();
                let pick = choose(values, chosen, 150, move |v| {
                    act(MotionAct::Source(id, Source::Note { channel, value: v.0, glide }))
                });
                cells = cells.push(column![label("Value of the note", SMALL, c.muted), pick].spacing(8).width(160));
                cells = cells.push(cell("glide"));
            }
        }
        let look = if modulator.on { Look::On } else { Look::Plain };
        let body = row![
            icon_button("power", "Switch on or off", look, Some(act(MotionAct::Toggle(id)))),
            name,
            cells,
            cell("depth"),
            space::horizontal(),
            icon_button("trash", "Remove the modulator", Look::Plain, Some(act(MotionAct::Remove(id)))),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        container(body).padding(10).width(Length::Fill).style(theme::surface).into()
    }

    fn move_row(&self, automation: &Arc<Automation>) -> Element<'_, Message> {
        let c = colors();
        let id = automation.id;
        let pattern = self.current_pattern();
        let bends = Bends {
            automation: automation.clone(),
            spec: self.automation_spec(automation),
            length: pattern.length(),
            grid: TICKS_PER_STEP / 4,
            playhead: self.pattern_tick().filter(|_| self.is_playing()),
            color: rgb(automation.color),
            dots: true,
        };
        let head = row![
            label(automation.name.clone(), TEXT, c.text),
            space::horizontal(),
            icon_button("wave", "Draw with a formula", Look::Plain, Some(Message::Formula(id))),
            icon_button("trash", "Remove this automation", Look::Plain, Some(Message::Motion(MotionAct::RemoveMove(id)))),
        ]
        .align_y(Alignment::Center);
        let curve = canvas::Canvas::new(bends).width(Length::Fill).height(86);
        let forms = self.forms_row(automation, rgb(automation.color));
        container(column![head, curve, forms].spacing(4)).padding(10).width(Length::Fill).style(theme::surface).into()
    }

    pub fn chosen_automation(&self) -> Option<(Clip, &Arc<Automation>)> {
        let project = self.project();
        let chosen = project.clips.iter().filter(|c| self.song.selected.contains(&c.id));
        chosen.filter_map(|c| if let ClipSource::Automation(id) = c.source { Some((*c, project.automation(id)?)) } else { None }).next()
    }

    fn clip_row(&self, clip: Clip, automation: &Arc<Automation>) -> Element<'_, Message> {
        let c = colors();
        let project = self.project();
        let owner = params::owner_name(project, &automation.target);
        let param = params::get(project, &self.controller.plugins, &automation.target);
        let moves = param.map_or_else(|| "What it moves is missing".into(), |p| format!("Moves {} of {owner}, now {}", p.name, p.text()));
        let open = match automation.target.owner {
            ParamOwner::Channel(id) | ParamOwner::ChannelMix(id) => Some(Message::OpenChannel(id)),
            ParamOwner::Track(id) => Some(Message::ShowTrack(id)),
            ParamOwner::Slot(id) => Some(Message::OpenSlot(id)),
            _ => None,
        };
        let within = self.tick() - clip.start as f64 + clip.offset as f64;
        let bends = Bends {
            automation: automation.clone(),
            spec: self.automation_spec(automation),
            length: automation.length().max(clip.offset + clip.length),
            grid: TICKS_PER_STEP,
            playhead: (self.song_mode && (clip.start as f64..clip.end() as f64).contains(&self.tick())).then_some(within),
            color: rgb(automation.color),
            dots: true,
        };
        let head = row![
            label(automation.name.clone(), TEXT, c.text),
            label(moves, SMALL, c.muted),
            space::horizontal(),
            open.map(|message| text_button(format!("Show {owner}"), Look::Raised, Some(message))),
            icon_button("wave", "Draw with a formula", Look::Plain, Some(Message::Formula(automation.id))),
            icon_button(
                "power",
                "Switch the clip on or off",
                if clip.mute { Look::Plain } else { Look::On },
                Some(Message::Song(SongAct::ToggleMute(clip.id))),
            ),
            icon_button("trash", "Remove the clip", Look::Plain, Some(Message::Song(SongAct::Remove(clip.id)))),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let curve = canvas::Canvas::new(bends).width(Length::Fill).height(150);
        let forms = self.forms_row(automation, rgb(automation.color));
        container(column![head, curve, forms].spacing(6)).padding(10).width(Length::Fill).style(theme::surface).into()
    }

    pub fn motion_view(&self) -> Element<'_, Message> {
        let c = colors();
        let project = self.project();
        let pattern = self.current_pattern();
        let title = |text: String, goal: Goal, hint: &'static str| {
            let add = menu_button(chip("plus", "Add"), "", move |at| Message::OpenPopup(Popup::Automate(goal), at));
            row![label(text, 13.0, c.text), add, label(hint, SMALL, c.muted)].spacing(12).align_y(Alignment::Center)
        };
        let mut list = column![].spacing(8);
        let chosen = self.chosen_automation();
        list = list.push(title("Automation in the song".into(), Goal::Song(None), match chosen {
            Some(_) => "Choose a shape, or double-click the curve for a new point. Right-click a point to remove it",
            None => "Click an automation clip in the song to change it here",
        }));
        list = list.extend(chosen.map(|(clip, automation)| self.clip_row(clip, automation)));
        list = list.push(space::vertical().height(6)).push(title(
            format!("Automation in {}", pattern.name),
            Goal::Pattern,
            "Starts again with every repeat of the pattern",
        ));
        for automation in pattern.moves.iter().rev() {
            list = list.push(self.move_row(automation));
        }
        list = list.push(space::vertical().height(6)).push(title(
            "Modulators".into(),
            Goal::Modulator,
            "Move a control with a wave, the level of a track or the notes",
        ));
        for modulator in &project.modulators {
            list = list.push(self.modulator_row(modulator));
        }
        let list = container(list).padding(iced::Padding { top: 10.0, right: 14.0, bottom: 14.0, left: 12.0 }).width(Length::Fill);
        scrollable(list).id(MOTION_LIST).style(theme::scroll).height(Length::Fill).into()
    }
}
