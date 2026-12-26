use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{button, column, container, row, scrollable, text_input};
use iced::{Color, Element, Event, Length, Rectangle, Renderer, Theme, mouse};
use zestloops_engine::controller::PART;
use zestloops_engine::{PluginOwner, Plugins};
use zestloops_model::patch::part_param;
use zestloops_model::{
    Automation, AutomationId, ClipId, ClipSource, Curve, Device, LaneId, Meter, ParamOwner, ParamTarget, Point, Project, Tick,
};

use crate::app::App;
use crate::browser::row_button;
use crate::kit::{Dial, SMALL, TEXT, label, tip};
use crate::message::{Dock, Message, MotionAct};
use crate::params::{self, Param, device_name};
use crate::theme::{self, Look, colors, rgb};

fn own_lane(project: &mut Project, start: Tick, length: Tick) -> LaneId {
    let fits = |lane: LaneId| {
        let mut clips = project.clips.iter().filter(|c| c.lane == lane);
        clips.all(|c| matches!(c.source, ClipSource::Automation(_)) && (c.end() <= start || c.start >= start + length))
    };
    let found = project.lanes.iter().filter(|l| !l.locked && project.is_lane_shown(l.id)).map(|l| l.id).find(|id| fits(*id));
    found.unwrap_or_else(|| project.add_lane())
}

const FEW: usize = 2;
const MANY: usize = 40;
const FLAT: f32 = 0.01;
const LEAST: f32 = 0.02;
const AROUND_LANES: f32 = 210.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Goal {
    Song(Option<(LaneId, Tick)>),
    Pattern,
    Modulator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Rise,
    Fall,
    Swell,
    Dip,
    Wave,
    Pump,
    Gate,
}

impl Form {
    pub const ALL: [Self; 7] = [Self::Rise, Self::Fall, Self::Swell, Self::Dip, Self::Wave, Self::Pump, Self::Gate];

    pub fn name(self) -> &'static str {
        match self {
            Self::Rise => "Rise",
            Self::Fall => "Fall",
            Self::Swell => "Up and down",
            Self::Dip => "Down and up",
            Self::Wave => "Wave, one for each bar",
            Self::Pump => "Pumping, on each beat",
            Self::Gate => "On and off, on each beat",
        }
    }

    fn part(self, length: Tick, meter: Meter) -> (Tick, Vec<(f64, f32, Curve)>) {
        let (soft, hard) = (Curve::Bend(0.2), Curve::Bend(-0.25));
        match self {
            Self::Rise => (length, vec![(0.0, 0.0, Curve::Linear), (1.0, 1.0, Curve::Linear)]),
            Self::Fall => (length, vec![(0.0, 1.0, Curve::Linear), (1.0, 0.0, Curve::Linear)]),
            Self::Swell => (length, vec![(0.0, 0.0, Curve::Linear), (0.5, 1.0, Curve::Linear), (1.0, 0.0, Curve::Linear)]),
            Self::Dip => (length, vec![(0.0, 1.0, Curve::Linear), (0.5, 0.0, Curve::Linear), (1.0, 1.0, Curve::Linear)]),
            Self::Wave => {
                let step = |at: f64, unit: f32| (at / 12.0, unit, Curve::Linear);
                let up = [(0.0, 0.0, soft), step(3.0, 0.5), step(4.0, 0.75), step(5.0, 0.933)];
                let down = [(0.5, 1.0, soft), step(9.0, 0.5), step(10.0, 0.25), step(11.0, 0.067)];
                (meter.ticks_per_bar(), [up, down].concat())
            }
            Self::Pump => (meter.ticks_per_beat(), vec![(0.0, 0.0, hard), (0.75, 1.0, Curve::Hold)]),
            Self::Gate => (meter.ticks_per_beat(), vec![(0.0, 1.0, Curve::Hold), (0.5, 0.0, Curve::Hold)]),
        }
    }

    pub fn points(self, length: Tick, meter: Meter) -> Vec<(Tick, f32, Curve)> {
        let length = length.max(1);
        let (every, part) = self.part(length, meter);
        let every = every.max(1);
        let place = |k: Tick| part.iter().map(move |p| (k * every + (p.0 * every as f64).round() as Tick, p.1, p.2));
        let all: Vec<_> = (0..=length / every).flat_map(place).collect();
        let mut points: Vec<_> = all.iter().copied().filter(|p| p.0 < length).collect();
        let last = points[points.len() - 1];
        let next = all.iter().find(|p| p.0 >= length).copied().unwrap_or((length, all[0].1, Curve::Linear));
        let along = (length - last.0) as f32 / (next.0 - last.0).max(1) as f32;
        let end = if last.2 == Curve::Hold { last.1 } else { last.1 + (next.1 - last.1) * last.2.shape(along) };
        points.push((length, end, Curve::Linear));
        points
    }
}

struct Picture {
    form: Form,
    color: Color,
}

impl canvas::Program<Message> for Picture {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut frame = Frame::new(renderer, size);
        let meter = Meter::default();
        let bars = if self.form == Form::Wave { 2 } else { 1 };
        let length = meter.ticks_per_bar() * bars;
        let points = self.form.points(length, meter);
        let at = |tick: f32, unit: f32| {
            iced::Point::new(1.0 + tick / length as f32 * (size.width - 2.0), 1.0 + (1.0 - unit) * (size.height - 2.0))
        };
        let path = Path::new(|b| {
            b.move_to(at(0.0, points[0].1));
            for pair in points.windows(2) {
                let (from, to) = (pair[0], pair[1]);
                for i in 1..=6 {
                    let x = i as f32 / 6.0;
                    b.line_to(at(from.0 as f32 + (to.0 - from.0) as f32 * x, from.1 + (to.1 - from.1) * from.2.shape(x)));
                }
                b.line_to(at(to.0 as f32, to.1));
            }
        });
        frame.stroke(&path, Stroke::default().with_color(self.color).with_width(1.5));
        vec![frame.into_geometry()]
    }

    fn update(&self, _: &mut (), _: &Event, _: Rectangle, _: mouse::Cursor) -> Option<canvas::Action<Message>> {
        None
    }
}

pub struct Group {
    pub name: String,
    pub color: Color,
    pub rows: Vec<(ParamTarget, Param)>,
    pub hidden: usize,
}

fn device_params(device: &Device, owner: PluginOwner, plugins: &Plugins) -> Vec<String> {
    match device {
        Device::BuiltIn { kind, .. } => {
            zestloops_dsp::device(kind).map(|k| k.params.iter().map(|p| p.id.to_string()).collect()).unwrap_or_default()
        }
        Device::Plugin(_) => plugins.get(owner).map(|p| p.params.iter().map(|p| p.index.to_string()).collect()).unwrap_or_default(),
        Device::Patch(patch) => {
            let inside = |part: &zestloops_model::patch::Part| {
                let id = part.id;
                let own = PART.iter().skip(1).take(3).map(|p| p.id.to_string());
                own.chain(device_params(&part.device, owner.with_part(id), plugins)).map(move |p| part_param(id, &p)).collect::<Vec<_>>()
            };
            patch.parts.iter().flat_map(inside).collect()
        }
    }
}

pub fn span(automation: &Automation, spec: &zestloops_dsp::ParamSpec) -> Option<(f32, f32)> {
    let units = || automation.points.iter().map(|p| spec.to_unit(p.value));
    let (low, high) = (units().fold(1.0, f32::min), units().fold(0.0, f32::max));
    (high - low > FLAT).then_some((low, high))
}

fn first_span(value: f32) -> (f32, f32) {
    if value > 0.05 { (0.0, value) } else { (0.0, 1.0) }
}

pub fn spread(points: &[Point], spec: &zestloops_dsp::ParamSpec, from: (f32, f32), to: (f32, f32)) -> Vec<Point> {
    let place = |unit: f32| to.0 + (unit - from.0) / (from.1 - from.0).max(1e-6) * (to.1 - to.0);
    points.iter().map(|p| Point { value: spec.from_unit(place(spec.to_unit(p.value))), ..*p }).collect()
}

impl App {
    fn all_params(&self) -> Vec<(String, Color, bool, Vec<ParamTarget>)> {
        let project = self.project();
        let plugins = &self.controller.plugins;
        let named = |owner: ParamOwner, names: Vec<String>| names.iter().map(|n| params::target(owner, n)).collect::<Vec<_>>();
        let own = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let mut list = Vec::new();
        for channel in &project.channels {
            let mut targets = named(ParamOwner::ChannelMix(channel.id), own(&["volume", "pan"]));
            targets.extend(named(ParamOwner::Channel(channel.id), device_params(&channel.device, PluginOwner::Channel(channel.id), plugins)));
            list.push((format!("{}, channel", channel.name), rgb(channel.color), Some(channel.id) == self.channel, targets));
        }
        let near = self.channel.and_then(|id| project.channel(id)).map(|c| c.track);
        for track in &project.tracks {
            let is_near = track.id == self.track || Some(track.id) == near;
            let mut targets = named(ParamOwner::Track(track.id), own(&["volume", "pan", "width"]));
            targets.extend(track.sends.iter().map(|s| params::send(track.id, s.to)));
            list.push((format!("{}, mixer track", track.name), rgb(track.color), is_near, targets));
            for slot in &track.slots {
                let mut targets = named(ParamOwner::Slot(slot.id), device_params(&slot.device, PluginOwner::Slot(slot.id), plugins));
                targets.push(params::slot(slot.id, "slot_mix"));
                list.push((format!("{}, {}", track.name, device_name(&slot.device)), rgb(track.color), is_near, targets));
            }
        }
        list.push(("Song".into(), colors().accent, false, named(ParamOwner::Project, own(&["tempo", "swing"]))));
        list.sort_by_key(|group| !group.2);
        list
    }

    pub fn param_groups(&self, goal: Goal, search: &str) -> Vec<Group> {
        let project = self.project();
        let search = search.to_lowercase();
        let words: Vec<&str> = search.split_whitespace().collect();
        let fits = |target: &ParamTarget| if goal == Goal::Modulator { params::can_modulate(target) } else { params::can_automate(target) };
        let known = |target: ParamTarget| self.shown(&target).map(|param| (target, param));
        let last = self.hint.clone().filter(|t| fits(t) && words.is_empty()).and_then(known);
        let mut groups: Vec<Group> = last
            .map(|(target, param)| Group {
                name: format!("Moved last: {}", params::owner_name(project, &target)),
                color: colors().accent,
                rows: vec![(target, param)],
                hidden: 0,
            })
            .into_iter()
            .collect();
        for (name, color, is_near, targets) in self.all_params() {
            let is_mixer = targets.first().is_some_and(|t| matches!(t.owner, ParamOwner::Track(_) | ParamOwner::Project));
            if words.is_empty() && !is_near && !is_mixer {
                continue;
            }
            let of = name.to_lowercase();
            let has = |param: &Param| {
                let own = param.name.to_lowercase();
                words.iter().all(|w| own.contains(w) || of.contains(w))
            };
            let mut rows: Vec<_> = targets.into_iter().filter(fits).filter_map(known).filter(|r| has(&r.1)).collect();
            let most = if words.is_empty() && !is_near { FEW } else { MANY };
            let hidden = rows.len().saturating_sub(most);
            rows.truncate(most);
            if !rows.is_empty() {
                groups.push(Group { name, color, rows, hidden });
            }
        }
        groups
    }

    pub fn param_list(&self, goal: Goal) -> (Element<'_, Message>, f32) {
        let c = colors();
        let mut list = column![];
        let mut height: f32 = 0.0;
        let groups = self.param_groups(goal, &self.plugin_search);
        let is_empty = groups.is_empty();
        for group in groups {
            list = list.push(container(label(group.name, SMALL, c.muted)).padding([5, 9]).height(24));
            height += 24.0;
            for (target, param) in group.rows {
                let value = param.text();
                let message = Message::Motion(MotionAct::Put(goal, target));
                list = list.push(row_button("curve", group.color, param.name, value, false, message));
                height += 28.0;
            }
            if group.hidden > 0 && !self.plugin_search.trim().is_empty() {
                list = list.push(container(label(format!("{} more", group.hidden), SMALL, c.faint)).padding([5, 9]));
                height += 24.0;
            }
        }
        let note = if is_empty { "No control has this name" } else { "Type to find the controls of every device" };
        if is_empty || self.plugin_search.trim().is_empty() {
            list = list.push(container(label(note, SMALL, c.muted)).padding([5, 9]));
            height += 24.0;
        }
        let search = text_input("What should move?", &self.plugin_search)
            .on_input(Message::PluginSearch)
            .size(TEXT)
            .padding([5, 8])
            .style(theme::input);
        let list = scrollable(container(list).padding(iced::Padding { right: 10.0, ..Default::default() })).style(theme::scroll);
        (column![search, list.height(Length::Fill)].spacing(6).into(), (height + 60.0).min(460.0))
    }

    pub fn put(&mut self, goal: Goal, target: ParamTarget) {
        match goal {
            Goal::Song(place) => self.automate(target, place),
            Goal::Pattern => {
                if self.chosen_automation().is_some() {
                    self.song.selected.clear();
                }
                self.motion_act(MotionAct::AddMove(target));
            }
            Goal::Modulator => self.motion_act(MotionAct::Add(target)),
        }
    }

    pub fn automate(&mut self, target: ParamTarget, place: Option<(LaneId, Tick)>) {
        let Some(param) = params::get(self.project(), &self.controller.plugins, &target) else { return };
        let project = self.project();
        let bar = project.meter.ticks_per_bar();
        let known = project.automations.iter().find(|a| a.target == target).map(|a| a.id);
        let old = known.and_then(|id| project.clips.iter().find(|c| c.source == ClipSource::Automation(id)));
        let name = format!("{} {}", params::owner_name(project, &target), param.name);
        let clip = match old.map(|c| c.id) {
            Some(clip) => {
                self.toast(format!("{name} already has a clip in the song. It is selected now."));
                clip
            }
            None => {
                let tick = if self.song_mode { self.tick() } else { 0.0 };
                let start = place.map_or_else(|| project.meter_map().bar_start(tick), |p| p.1);
                self.edit("Automate", |p| {
                    let next = |lane: LaneId| p.clips.iter().filter(|c| c.lane == lane && c.end() > start).map(|c| c.start).min();
                    let room = place.map(|(lane, _)| (lane, next(lane).map_or(bar * 4, |n| n.saturating_sub(start).min(bar * 4))));
                    let (lane, length) = room.filter(|r| r.1 >= bar).unwrap_or_else(|| (own_lane(p, start, bar * 4), bar * 4));
                    let id = known.unwrap_or_else(|| p.add_automation(&name, target, param.value, length));
                    let is_unused = !p.clips.iter().any(|c| c.lane == lane);
                    let is_unnamed = |name: &str| name.strip_prefix("Track ").is_some_and(|n| n.parse::<u32>().is_ok());
                    if let Some(lane) = p.lanes.iter_mut().find(|l| l.id == lane && is_unused && is_unnamed(&l.name)) {
                        lane.name.clone_from(&name);
                    }
                    p.add_clip(lane, start, length, ClipSource::Automation(id))
                })
            }
        };
        self.song.selected = [clip].into();
        self.set_song_mode(true);
        self.show_page(Dock::Motion);
        self.show_clip(clip);
    }

    pub fn show_clip(&mut self, id: ClipId) {
        let Some(clip) = self.clip(id) else { return };
        let project = self.project();
        let Some(row) = project.lanes.iter().filter(|l| project.is_lane_shown(l.id)).position(|l| l.id == clip.lane) else { return };
        let room = self.size.height / self.settings.scale - self.dock_height - AROUND_LANES;
        let seen = (room / self.song.lane_height).floor().max(1.0);
        let top = self.song.top.min(row as f32).max(row as f32 + 1.0 - seen);
        let (from, wide) = (self.song.from, self.song_seen());
        let is_shown = (from..from + wide * 0.9).contains(&(clip.start as f64));
        let from = if is_shown { from } else { clip.start as f64 - wide * 0.05 };
        let _ = self.song_act(crate::message::SongAct::Look { from, top });
    }

    fn found(&self, id: AutomationId) -> Option<(&Automation, Tick)> {
        let project: &Project = self.project();
        let pattern = self.current_pattern();
        if let Some(own) = pattern.moves.iter().find(|m| m.id == id) {
            return Some((own, pattern.length()));
        }
        let clips = project.clips.iter().filter(|c| c.source == ClipSource::Automation(id));
        let length = clips.map(|c| c.offset + c.length).max();
        project.automation(id).map(|a| (&**a, length.unwrap_or(a.length())))
    }

    pub fn use_form(&mut self, id: AutomationId, form: Form) {
        let Some((automation, length)) = self.found(id) else { return };
        let spec = self.automation_spec(automation);
        let first = automation.points.first().map_or(0.0, |p| spec.to_unit(p.value));
        let (low, high) = span(automation, &spec).unwrap_or_else(|| first_span(first));
        let points = form.points(length, self.project().meter).into_iter();
        let points = points.map(|(tick, unit, curve)| Point { tick, value: spec.from_unit(low + unit * (high - low)), curve });
        let points = points.collect();
        self.history.end_gesture();
        self.motion_act(MotionAct::Points(id, points));
        self.history.end_gesture();
    }

    pub fn use_span(&mut self, id: AutomationId, low: Option<f32>, high: Option<f32>) {
        let Some((automation, _)) = self.found(id) else { return };
        let spec = self.automation_spec(automation);
        let Some(old) = span(automation, &spec) else { return };
        let new = match (low, high) {
            (Some(low), _) => (low.clamp(0.0, old.1 - LEAST), old.1),
            (_, Some(high)) => (old.0, high.clamp(old.0 + LEAST, 1.0)),
            _ => old,
        };
        let points = spread(&automation.points, &spec, old, new);
        self.motion_act(MotionAct::Points(id, points));
    }

    pub fn forms_row<'a>(&self, automation: &Automation, color: Color) -> Element<'a, Message> {
        let c = colors();
        let id = automation.id;
        let spec = self.automation_spec(automation);
        let forms = Form::ALL.map(|form| {
            let picture = canvas::Canvas::new(Picture { form, color: c.soft }).width(30).height(14);
            let press = button(picture).padding([7, 7]).style(theme::button_style(Look::Plain));
            tip(press.on_press(Message::Motion(MotionAct::Form(id, form))), form.name())
        });
        let mut content = row(forms).spacing(2).align_y(iced::Alignment::Center);
        if let Some((low, high)) = span(automation, &spec) {
            let param = params::get(self.project(), &self.controller.plugins, &automation.target);
            let text = |unit: f32| param.clone().map_or_else(String::new, |p| Param { value: spec.from_unit(unit), ..p }.text());
            let end = |name: &'static str, unit: f32, to: fn(AutomationId, f32) -> MotionAct| {
                let dial = canvas::Canvas::new(Dial { unit, color, to: Box::new(move |unit| Message::Motion(to(id, unit))), done: Message::Motion(MotionAct::Done) });
                row![dial.width(24).height(24), column![label(name, 10.0, c.muted), label(text(unit), SMALL, c.text)]]
                    .spacing(6)
                    .align_y(iced::Alignment::Center)
            };
            content = content
                .push(iced::widget::space::horizontal().width(8))
                .push(container(end("Lowest", low, MotionAct::Low)).width(92))
                .push(container(end("Highest", high, MotionAct::High)).width(92));
        }
        content.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_fills_its_length_in_order() {
        for form in Form::ALL {
            for (length, meter) in [(15_360, Meter::default()), (3840, Meter::new(3, 4)), (500, Meter::default()), (1, Meter::new(7, 8))] {
                let points = form.points(length, meter);
                assert_eq!((points[0].0, points[points.len() - 1].0), (0, length), "{form:?} {length}");
                assert!(points.windows(2).all(|p| p[0].0 < p[1].0), "{form:?} {length} {points:?}");
                assert!(points.iter().all(|p| (0.0..=1.0).contains(&p.1)), "{form:?} {length} {points:?}");
            }
        }
        let ends = |form: Form| form.points(3840, Meter::default()).last().unwrap().1;
        assert_eq!((ends(Form::Rise), ends(Form::Fall), ends(Form::Wave), ends(Form::Pump), ends(Form::Gate)), (1.0, 0.0, 0.0, 1.0, 0.0));
        assert_eq!(Form::Pump.points(3840, Meter::default()).len(), 9);
    }
}
