use std::collections::HashSet;
use std::sync::Arc;

use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{column, container, row, space};
use iced::{Alignment, Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Task, Theme, Vector, keyboard, mouse};
use zestloops_dsp::ParamSpec;
use zestloops_model::{
    Automation, AutomationId, Clip, ClipId, ClipSource, Curve, Lane, LaneId, Marker, MeterMap, Pattern, Sound, TICKS_PER_QUARTER,
    Tick,
};

use crate::app::App;
use crate::drag::{Load, Spot};
use crate::kit::{Place, Presses, SMALL, choose, draw_text, icon_button, label, line, rounded, scroll_lines, small_icon, text_button, tip};
use crate::layer::{Layers, fingerprint};
use crate::launch::LaunchLook;
use crate::message::{LaunchAct, Message, Popup, Snap, SongAct, Tool};
use crate::notes::{PULL, RULER, draw_band, draw_ruler, pulled, snapped};
use crate::samples::Peaks;
use crate::scroll_bar::ScrollBar;
use crate::theme::{self, Look, colors, fade, mix, rgb};

pub const HEAD: f32 = 132.0;
const TITLE: f32 = 15.0;
const EDGE: f32 = 7.0;
const AWAY: Size = Size::new(42.0, RULER - 4.0);
const CROWDED: f64 = 10.0;

#[derive(Debug, Clone)]
pub struct SongView {
    pub from: f64,
    pub scale: f32,
    pub top: f32,
    pub lane_height: f32,
    pub snap: Snap,
    pub tool: Tool,
    pub brush: ClipSource,
    pub selected: HashSet<ClipId>,
    pub follows: bool,
}

impl SongView {
    pub fn new(brush: ClipSource) -> Self {
        Self {
            from: 0.0,
            scale: 0.025,
            top: 0.0,
            lane_height: 52.0,
            snap: Snap::Bar,
            tool: Tool::Draw,
            brush,
            selected: HashSet::new(),
            follows: true,
        }
    }
}

pub enum Content {
    Notes(Arc<Pattern>),
    Wave { peaks: Option<Arc<Peaks>>, frames_per_tick: f64, frames: f64, gain: f32, sound: Sound },
    Curve { automation: Arc<Automation>, spec: ParamSpec },
}

pub struct ClipView {
    pub clip: Clip,
    pub row: usize,
    pub name: String,
    pub color: Color,
    pub selected: bool,
    pub content: Content,
}

pub struct Lanes {
    pub lanes: Vec<Lane>,
    pub clips: Vec<ClipView>,
    pub from: f64,
    pub scale: f32,
    pub top: f32,
    pub lane_height: f32,
    pub grid: Tick,
    pub tool: Tool,
    pub snap: Snap,
    pub meters: MeterMap,
    pub open: Vec<(bool, bool)>,
    pub playhead: Option<f64>,
    pub loop_region: Option<(Tick, Tick)>,
    pub markers: Vec<Marker>,
    pub brush_length: Tick,
    pub song_mode: bool,
    pub launched: Vec<(ClipId, LaunchLook)>,
    pub revision: u64,
}

#[derive(Debug, Clone, Default)]
enum Drag {
    #[default]
    None,
    Move { tick: f64, row: i32, clips: Vec<(Clip, usize)>, anchor: Tick },
    End { tick: f64, clips: Vec<(Clip, usize)>, anchor: Tick },
    Start { tick: f64, clips: Vec<(Clip, usize)>, anchor: Tick },
    Paint { row: usize, next: Tick },
    Erase { last: Point, spot: Option<(Point, LaneId, Tick, Point)> },
    Band { from: Point, to: Point, keep: Vec<ClipId> },
    Pan { tick: f64, row: f32 },
    Seek,
    Loop { from: Tick, moved: bool, screen: Point },
    Slip { tick: f64, clips: Vec<(Clip, usize)>, anchor: Tick },
    Fade { clip: ClipId, out: bool },
    Point { id: AutomationId, clip: ClipId, index: usize },
    Bend { id: AutomationId, index: usize, y: f32, amount: f32 },
}

#[derive(Default)]
pub struct LanesState {
    drag: Drag,
    modifiers: keyboard::Modifiers,
    presses: Presses,
    layers: Layers,
}

fn nearest(tick: f64, grid: Tick) -> i64 {
    ((tick / grid as f64).round() * grid as f64) as i64
}

impl Lanes {
    fn x(&self, tick: f64) -> f32 {
        HEAD + ((tick - self.from) * self.scale as f64) as f32
    }

    fn tick(&self, x: f32) -> f64 {
        self.from + ((x - HEAD) / self.scale) as f64
    }

    fn y(&self, row: usize) -> f32 {
        RULER + (row as f32 - self.top) * self.lane_height
    }

    fn row(&self, y: f32) -> i32 {
        ((y - RULER) / self.lane_height + self.top).floor() as i32
    }

    fn bounds(&self, view: &ClipView) -> Rectangle {
        let width = (view.clip.length as f32 * self.scale).max(3.0);
        Rectangle::new(
            Point::new(self.x(view.clip.start as f64), self.y(view.row) + 1.0),
            Size::new(width, self.lane_height - 2.0),
        )
    }

    fn body(&self, view: &ClipView) -> Rectangle {
        let b = self.bounds(view);
        let title = if b.height > 34.0 { TITLE } else { 0.0 };
        Rectangle::new(Point::new(b.x, b.y + title), Size::new(b.width, b.height - title))
    }

    fn under(&self, at: Point) -> Option<&ClipView> {
        self.clips.iter().rev().find(|view| self.bounds(view).contains(at))
    }

    fn step(&self, state: &LanesState) -> Tick {
        if state.modifiers.alt() { 1 } else { self.grid }
    }

    fn edge(&self, tick: f64) -> Option<Tick> {
        let clips = self.clips.iter().filter(|v| !v.selected).flat_map(|v| [v.clip.start, v.clip.end()]);
        let marks = self.markers.iter().map(|m| m.tick).chain(self.loop_region.into_iter().flat_map(|(a, b)| [a, b]));
        let rest = self.playhead.map(|t| t.round() as Tick).into_iter().chain([0]);
        pulled(tick, clips.chain(marks).chain(rest), (PULL / self.scale) as f64)
    }

    fn shift(&self, anchor: Tick, length: Tick, by: f64, step: Tick) -> i64 {
        if self.snap != Snap::Edges || step <= 1 {
            return self.near(anchor as f64 + by, step) - anchor as i64;
        }
        let pull = |from: Tick| self.edge(from as f64 + by).map(|to| to as i64 - from as i64);
        let far = |moved: &i64| (*moved as f64 - by).abs();
        let both = [pull(anchor), pull(anchor + length)];
        both.into_iter().flatten().min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(by.round() as i64)
    }

    fn near(&self, tick: f64, step: Tick) -> i64 {
        if self.snap == Snap::Edges && step > 1 {
            return self.edge(tick).map_or(tick.round() as i64, |edge| edge as i64);
        }
        if step <= 1 || self.meters.is_constant() {
            return nearest(tick, step);
        }
        if self.snap == Snap::Bar {
            return self.meters.nearest_bar(tick.max(0.0)) as i64;
        }
        let part = self.meters.at(tick);
        let step = self.snap.ticks(part.meter).min(step.max(self.snap.ticks(part.meter)));
        part.tick as i64 + nearest(tick - part.tick as f64, step)
    }

    fn before(&self, tick: f64, step: Tick) -> Tick {
        if let Some(edge) = self.edge(tick).filter(|_| self.snap == Snap::Edges && step > 1) {
            return edge;
        }
        if step <= 1 || self.meters.is_constant() {
            return snapped(tick, step);
        }
        if self.snap == Snap::Bar {
            return self.meters.bar_start(tick);
        }
        let part = self.meters.at(tick);
        part.tick + snapped(tick - part.tick as f64, self.snap.ticks(part.meter))
    }

    fn is_locked(&self, view: &ClipView) -> bool {
        self.lanes[view.row].locked
    }

    fn fade_points(&self, view: &ClipView) -> Option<[Point; 2]> {
        let Content::Wave { sound, .. } = &view.content else { return None };
        let (b, body) = (self.bounds(view), self.body(view));
        if b.width < 30.0 {
            return None;
        }
        let y = body.y + 6.0;
        let wide = |ticks: Tick| ticks as f32 * self.scale;
        Some([Point::new(b.x + wide(sound.fade_in).min(b.width), y), Point::new(b.x + b.width - wide(sound.fade_out).min(b.width), y)])
    }

    fn fade_under(&self, view: &ClipView, at: Point) -> Option<bool> {
        let points = self.fade_points(view)?;
        points.iter().position(|p| p.distance(at) < 6.5).map(|i| i == 1)
    }

    fn point_at(&self, view: &ClipView, body: Rectangle, tick: Tick, unit: f32) -> Point {
        let x = self.x(view.clip.start as f64 + tick as f64 - view.clip.offset as f64);
        Point::new(x, body.y + 5.0 + (1.0 - unit) * (body.height - 10.0))
    }

    fn unit_at(&self, body: Rectangle, y: f32) -> f32 {
        (1.0 - (y - body.y - 5.0) / (body.height - 10.0)).clamp(0.0, 1.0)
    }

    fn point_under(&self, view: &ClipView, at: Point) -> Option<usize> {
        let Content::Curve { automation, spec } = &view.content else { return None };
        if automation.is_dense(CROWDED / self.scale as f64) {
            return None;
        }
        let body = self.body(view);
        automation
            .points
            .iter()
            .position(|p| self.point_at(view, body, p.tick, spec.to_unit(p.value)).distance(at) < 7.0)
    }

    fn middle(&self, view: &ClipView, index: usize) -> Option<Point> {
        let Content::Curve { automation, spec } = &view.content else { return None };
        let (a, b) = (automation.points.get(index)?, automation.points.get(index + 1)?);
        let tick = (a.tick + b.tick) / 2;
        let wide = (b.tick - a.tick) as f32 * self.scale > 26.0;
        let unit = spec.to_unit(automation.value_at(tick as f64));
        (wide && a.value != b.value).then(|| self.point_at(view, self.body(view), tick, unit))
    }

    fn bend_under(&self, view: &ClipView, at: Point) -> Option<usize> {
        let Content::Curve { automation, .. } = &view.content else { return None };
        (0..automation.points.len()).find(|i| self.middle(view, *i).is_some_and(|m| m.distance(at) < 6.0))
    }

    fn picked(&self, view: &ClipView, add: bool) -> Vec<&ClipView> {
        let keep = view.selected || add;
        self.clips.iter().filter(|v| v.clip.id == view.clip.id || (keep && v.selected)).collect()
    }

    fn press_clip(&self, state: &mut LanesState, view: &ClipView, at: Point) -> Option<SongAct> {
        let again = state.presses.is_double(at);
        let tick = self.tick(at.x);
        if self.tool == Tool::Cut {
            return Some(SongAct::Split(view.clip.id, self.near(tick, self.step(state)).max(0) as Tick));
        }
        if self.tool == Tool::Slip {
            let clips = self.picked(view, false).iter().map(|v| (v.clip, v.row)).collect();
            state.drag = Drag::Slip { tick, clips, anchor: view.clip.start };
            return None;
        }
        if let Some(out) = self.fade_under(view, at) {
            state.drag = Drag::Fade { clip: view.clip.id, out };
            return Some(SongAct::Select(vec![view.clip.id]));
        }
        let body = self.body(view);
        if let Content::Curve { automation, spec } = &view.content
            && body.contains(at)
        {
            if let Some(index) = self.point_under(view, at) {
                state.drag = Drag::Point { id: automation.id, clip: view.clip.id, index };
                return Some(SongAct::Select(vec![view.clip.id]));
            }
            if let Some(index) = self.bend_under(view, at) {
                let amount = match automation.points[index].curve {
                    Curve::Bend(amount) => amount,
                    _ => 0.0,
                };
                state.drag = Drag::Bend { id: automation.id, index, y: at.y, amount };
                return Some(SongAct::Select(vec![view.clip.id]));
            }
            if again {
                let inside = (tick - view.clip.start as f64 + view.clip.offset as f64).max(0.0) as Tick;
                let value = spec.from_unit(self.unit_at(body, at.y));
                let mut points = automation.points.clone();
                let index = points.partition_point(|p| p.tick <= inside);
                points.insert(index, zestloops_model::Point { tick: inside, value, curve: Curve::Linear });
                state.drag = Drag::Point { id: automation.id, clip: view.clip.id, index };
                return Some(SongAct::Points(automation.id, points));
            }
        } else if again {
            state.drag = Drag::None;
            return Some(SongAct::Open(view.clip.id));
        }
        let picked = self.picked(view, state.modifiers.shift());
        let clips: Vec<_> = picked.iter().map(|v| (v.clip, v.row)).collect();
        let ids = clips.iter().map(|c| c.0.id).collect();
        let b = self.bounds(view);
        let edge = EDGE.min(b.width / 4.0);
        state.drag = if at.x > b.x + b.width - edge {
            Drag::End { tick, clips, anchor: view.clip.end() }
        } else if at.x < b.x + edge {
            Drag::Start { tick, clips, anchor: view.clip.start }
        } else {
            Drag::Move { tick, row: self.row(at.y), clips, anchor: view.clip.start }
        };
        Some(SongAct::Pick(view.clip.id, ids))
    }

    pub fn away(&self, size: Size) -> Option<(Rectangle, f64)> {
        let tick = self.playhead?;
        let x = self.x(tick);
        let is_left = x < HEAD;
        let left = if is_left { HEAD + 3.0 } else { size.width - AWAY.width - 3.0 };
        (is_left || x > size.width).then(|| (Rectangle::new(Point::new(left, 2.0), AWAY), tick))
    }

    fn is_on_away(&self, bounds: Rectangle, cursor: mouse::Cursor) -> bool {
        let at = cursor.position_in(bounds);
        at.zip(self.away(bounds.size())).is_some_and(|(at, (area, _))| area.contains(at))
    }

    fn draw_away(&self, frame: &mut Frame, size: Size) {
        let Some((area, tick)) = self.away(size) else { return };
        let color = if self.song_mode { colors().accent } else { colors().faint };
        let ink = theme::readable_on(color);
        let is_left = tick < self.from;
        let (tip, way) = if is_left { (area.x + 5.0, 5.0) } else { (area.x + area.width - 5.0, -5.0) };
        let middle = area.center_y();
        let arrow = Path::new(|b| {
            b.move_to(Point::new(tip, middle));
            b.line_to(Point::new(tip + way, middle - 4.0));
            b.line_to(Point::new(tip + way, middle + 4.0));
            b.close();
        });
        let bar = self.meters.bar_number(tick) + 1;
        rounded(frame, area.position(), area.size(), 4.0, color);
        frame.fill(&arrow, ink);
        draw_text(frame, bar.to_string(), Point::new(area.center_x() + way / 2.0, middle), 11.0, ink, Place::Center);
    }

    fn hold(&self, at: Point) -> Drag {
        Drag::Pan { tick: self.tick(at.x), row: self.top + (at.y - RULER) / self.lane_height }
    }

    fn press(&self, state: &mut LanesState, at: Point) -> Option<SongAct> {
        if at.y < RULER {
            if let Some(marker) = self.marker_under(at) {
                return Some(SongAct::Seek(marker.tick as f64));
            }
            if at.x > HEAD {
                state.drag = Drag::Seek;
                return Some(SongAct::Seek(self.tick(at.x).max(0.0)));
            }
            return None;
        }
        if self.tool == Tool::Hand && at.x >= HEAD {
            state.drag = self.hold(at);
            return None;
        }
        let row = self.row(at.y);
        let lane = self.lanes.get(usize::try_from(row).ok()?)?;
        if at.x < HEAD {
            if at.x < 22.0 && self.open.get(row as usize).is_some_and(|o| o.0) {
                return Some(SongAct::FoldLane(lane.id));
            }
            if at.x > HEAD - 30.0 {
                return Some(SongAct::MuteLane(lane.id));
            }
            let mut inside = self.clips.iter().filter(|v| v.clip.lane == lane.id).map(|v| v.clip.id);
            return match state.presses.is_double(at) {
                true => inside.next().map(SongAct::Open),
                false => Some(SongAct::Select(inside.collect())),
            };
        }
        if let Some(view) = self.under(at) {
            return if self.is_locked(view) { None } else { self.press_clip(state, view, at) };
        }
        if self.tool != Tool::Draw || state.modifiers.command() {
            let keep: Vec<ClipId> = match state.modifiers.shift() {
                true => self.clips.iter().filter(|v| v.selected).map(|v| v.clip.id).collect(),
                false => Vec::new(),
            };
            state.drag = Drag::Band { from: at, to: at, keep: keep.clone() };
            return Some(SongAct::Select(keep));
        }
        if lane.locked {
            return None;
        }
        let start = self.before(self.tick(at.x), self.step(state));
        state.drag = Drag::Paint { row: row as usize, next: start + self.brush_length };
        Some(SongAct::Add { lane: lane.id, start })
    }

    fn press_right(&self, state: &mut LanesState, at: Point, screen: Point) -> Option<SongAct> {
        if at.y < RULER {
            if let Some(marker) = self.marker_under(at) {
                return Some(SongAct::MarkerMenu(marker.tick, screen));
            }
            let tick = self.near(self.tick(at.x), self.grid).max(0) as Tick;
            state.drag = Drag::Loop { from: tick, moved: false, screen };
            return None;
        }
        let row = usize::try_from(self.row(at.y)).ok()?;
        if at.x < HEAD {
            return Some(SongAct::LaneMenu(self.lanes.get(row)?.id, screen));
        }
        let view = self.under(at);
        let spot = self.lanes.get(row).filter(|l| view.is_none() && !l.locked).map(|l| (l.id, self.meters.bar_start(self.tick(at.x))));
        if let (Tool::Hand | Tool::Select, Some((lane, start))) = (self.tool, spot) {
            return Some(SongAct::AddMenu(lane, start, screen));
        }
        if self.tool == Tool::Hand {
            return Some(SongAct::Menu(view?.clip.id, screen));
        }
        if let Some(view) = view
            && let (Content::Curve { automation, .. }, Some(index)) = (&view.content, self.point_under(view, at))
            && automation.points.len() > 1
        {
            let mut points = automation.points.clone();
            points.remove(index);
            return Some(SongAct::Points(automation.id, points));
        }
        if self.tool == Tool::Select {
            return Some(SongAct::Menu(view?.clip.id, screen));
        }
        state.drag = Drag::Erase { last: at, spot: spot.map(|(lane, start)| (at, lane, start, screen)) };
        view.filter(|v| !self.is_locked(v)).map(|v| SongAct::Remove(v.clip.id))
    }

    fn moved(&self, clips: &[(Clip, usize)], moved: i64, down: i32) -> Vec<Clip> {
        let first = clips.iter().map(|c| c.0.start as i64).min().unwrap_or(0);
        let low = clips.iter().map(|c| c.1 as i32).min().unwrap_or(0);
        let high = clips.iter().map(|c| c.1 as i32).max().unwrap_or(0);
        let down = down.clamp(-low, self.lanes.len() as i32 - 1 - high);
        let moved = moved.max(-first);
        let place = |(clip, row): &(Clip, usize)| Clip {
            start: (clip.start as i64 + moved) as Tick,
            lane: self.lanes[(*row as i32 + down) as usize].id,
            ..*clip
        };
        clips.iter().map(place).collect()
    }

    fn changed(&self, clips: Vec<Clip>) -> Option<SongAct> {
        let same = |c: &Clip| self.clips.iter().any(|v| v.clip == *c);
        (!clips.iter().all(same)).then_some(SongAct::Change(clips))
    }

    fn drag(&self, state: &mut LanesState, at: Point) -> Option<SongAct> {
        let grid = self.step(state);
        let now = self.tick(at.x);
        match &mut state.drag {
            Drag::None => None,
            Drag::Seek => Some(SongAct::Seek(now.max(0.0))),
            Drag::Loop { from, moved, .. } => {
                let to = self.near(now, self.grid).max(0) as Tick;
                if to == *from && !*moved {
                    return None;
                }
                *moved = true;
                Some(SongAct::Loop((to != *from).then(|| (to.min(*from), to.max(*from)))))
            }
            Drag::Slip { tick, clips, anchor } => {
                let by = self.near(*anchor as f64 + now - *tick, grid) - *anchor as i64;
                let slip = |(clip, _): &(Clip, usize)| {
                    let moved = clip.offset as i64 - by;
                    let view = self.clips.iter().find(|v| v.clip.id == clip.id);
                    let offset = match view.map(|v| &v.content) {
                        Some(Content::Notes(pattern)) => moved.rem_euclid(pattern.length().max(1) as i64),
                        Some(Content::Wave { frames, frames_per_tick, .. }) => {
                            let last = (frames / frames_per_tick) as i64 - clip.length as i64;
                            moved.clamp(0, last.max(clip.offset as i64).max(0))
                        }
                        _ => moved.max(0),
                    };
                    Clip { offset: offset as Tick, ..*clip }
                };
                let new = clips.iter().map(slip).collect();
                self.changed(new)
            }
            Drag::Fade { clip, out } => {
                let view = self.clips.iter().find(|v| v.clip.id == *clip)?;
                let mut new = view.clip;
                let ClipSource::Audio { sound, .. } = &mut new.source else { return None };
                let (start, end) = (new.start as f64, new.start as f64 + new.length as f64);
                let long = if *out { end - now } else { now - start };
                let long = long.clamp(0.0, new.length as f64);
                let long = if long * (self.scale as f64) < 3.0 { 0 } else { long.round() as Tick };
                if *out {
                    sound.fade_out = long;
                    sound.fade_in = sound.fade_in.min(new.length - long);
                } else {
                    sound.fade_in = long;
                    sound.fade_out = sound.fade_out.min(new.length - long);
                }
                self.changed(vec![new])
            }
            Drag::Move { tick, row, clips, anchor } => {
                let end = clips.iter().filter(|c| c.0.start == *anchor).map(|c| c.0.length).max().unwrap_or(0);
                let by = self.shift(*anchor, end, now - *tick, grid);
                let new = self.moved(clips, by, self.row(at.y) - *row);
                self.changed(new)
            }
            Drag::End { tick, clips, anchor } => {
                let by = self.near(*anchor as f64 + now - *tick, grid) - *anchor as i64;
                let resize = |(clip, _): &(Clip, usize)| {
                    let length = (clip.length as i64 + by).max(grid.min(clip.length) as i64).max(1);
                    Clip { length: length as Tick, ..*clip }
                };
                let new = clips.iter().map(resize).collect();
                self.changed(new)
            }
            Drag::Start { tick, clips, anchor } => {
                let by = self.near(*anchor as f64 + now - *tick, grid) - *anchor as i64;
                let resize = |(clip, _): &(Clip, usize)| {
                    let by = by.clamp(-(clip.offset.min(clip.start) as i64), clip.length as i64 - 1);
                    Clip {
                        start: (clip.start as i64 + by) as Tick,
                        offset: (clip.offset as i64 + by) as Tick,
                        length: (clip.length as i64 - by) as Tick,
                        ..*clip
                    }
                };
                let new = clips.iter().map(resize).collect();
                self.changed(new)
            }
            Drag::Paint { row, next } => {
                let start = *next;
                let lane = self.lanes.get(*row)?.id;
                if now < start as f64 {
                    return None;
                }
                let count = ((now - start as f64) / self.brush_length as f64) as u32 + 1;
                *next += self.brush_length * count;
                Some(SongAct::AddMany { lane, start, count })
            }
            Drag::Erase { last, spot } => {
                *spot = spot.filter(|s| s.0.distance(at) < 4.0);
                let path = std::mem::replace(last, at);
                let steps = (path.distance(at) / 4.0).ceil().max(1.0) as usize;
                let along = |i: usize| path + (at - path) * (i as f32 / steps as f32);
                let mut ids: Vec<ClipId> = (0..=steps).filter_map(|i| self.under(along(i))).filter(|v| !self.is_locked(v)).map(|v| v.clip.id).collect();
                ids.dedup();
                (!ids.is_empty()).then_some(SongAct::RemoveMany(ids))
            }
            Drag::Band { from, to, keep } => {
                *to = at;
                let area = Rectangle::new(
                    Point::new(from.x.min(at.x), from.y.min(at.y)),
                    Size::new((from.x - at.x).abs().max(1.0), (from.y - at.y).abs().max(1.0)),
                );
                let inside = |v: &&ClipView| {
                    keep.contains(&v.clip.id) || (!self.is_locked(v) && self.bounds(v).intersects(&area))
                };
                Some(SongAct::Select(self.clips.iter().filter(inside).map(|v| v.clip.id).collect()))
            }
            Drag::Pan { tick, row } => {
                let top = *row - (at.y - RULER) / self.lane_height;
                Some(SongAct::Look { from: *tick - ((at.x - HEAD) / self.scale) as f64, top })
            }
            Drag::Point { id, clip, index } => {
                let view = self.clips.iter().find(|v| v.clip.id == *clip)?;
                let Content::Curve { automation, spec } = &view.content else { return None };
                let mut points = automation.points.clone();
                let low = index.checked_sub(1).map_or(0, |i| points[i].tick + 1);
                let high = points.get(*index + 1).map_or(Tick::MAX, |p| p.tick.saturating_sub(1)).max(low);
                let inside = nearest(now, grid.min(240)) - view.clip.start as i64 + view.clip.offset as i64;
                let point = points.get_mut(*index)?;
                point.tick = (inside.max(0) as Tick).clamp(low, high);
                point.value = spec.from_unit(self.unit_at(self.body(view), at.y));
                Some(SongAct::Points(*id, points))
            }
            Drag::Bend { id, index, y, amount } => {
                let view = self.clips.iter().find(|v| matches!(v.clip.source, ClipSource::Automation(a) if a == *id))?;
                let Content::Curve { automation, spec } = &view.content else { return None };
                let mut points = automation.points.clone();
                let rises = spec.to_unit(points.get(*index + 1)?.value) > spec.to_unit(points[*index].value);
                let by = (at.y - *y) / 60.0 * if rises { 1.0 } else { -1.0 };
                let bend = (*amount + by).clamp(-1.0, 1.0);
                points[*index].curve = if bend.abs() < 0.03 { Curve::Linear } else { Curve::Bend(bend) };
                Some(SongAct::Points(*id, points))
            }
        }
    }

    fn key_of(&self) -> u64 {
        let c = colors();
        let selected: Vec<bool> = self.clips.iter().map(|v| v.selected).collect();
        let loaded = self.clips.iter().filter(|v| matches!(v.content, Content::Wave { peaks: Some(_), .. })).count();
        let view = (self.from.to_bits(), self.scale.to_bits(), self.top.to_bits(), self.lane_height.to_bits());
        fingerprint((
            (self.revision, selected, loaded, view),
            (self.grid, self.song_mode, self.loop_region),
            (c.accent.into_rgba8(), c.canvas.into_rgba8()),
        ))
    }

    fn draw_grid(&self, frame: &mut Frame, size: Size) {
        let c = colors();
        frame.fill_rectangle(Point::ORIGIN, size, c.inset);
        for (row, _) in self.lanes.iter().enumerate() {
            let y = self.y(row);
            if y + self.lane_height < RULER || y > size.height {
                continue;
            }
            if row % 2 == 0 {
                frame.fill_rectangle(Point::new(HEAD, y), Size::new(size.width, self.lane_height), fade(c.surface, 0.45));
            }
            line(frame, Point::new(HEAD, y + self.lane_height), Point::new(size.width, y + self.lane_height), c.line_soft, 1.0);
        }
        let to = self.tick(size.width);
        for (start, number, meter) in self.meters.bars(self.from, to) {
            let long = self.meters.next_bar(start as f64) - start;
            let mut each = |every: Tick, color: Color| {
                if every as f32 * self.scale < 8.0 {
                    return;
                }
                for tick in (0..long).step_by(every.max(1) as usize) {
                    let x = self.x((start + tick) as f64);
                    if x >= HEAD && x <= size.width {
                        line(frame, Point::new(x, RULER), Point::new(x, size.height), color, 1.0);
                    }
                }
            };
            if self.snap != Snap::Bar {
                each(self.snap.ticks(meter).max(120), fade(c.line_soft, 0.5));
            }
            each(meter.ticks_per_beat(), fade(c.line_soft, 0.8));
            let strong = (number - self.meters.at(start as f64).bar).is_multiple_of(4);
            if strong || long as f32 * self.scale >= 8.0 {
                let x = self.x(start as f64);
                if x >= HEAD {
                    line(frame, Point::new(x, RULER), Point::new(x, size.height), if strong { c.line } else { fade(c.line, 0.8) }, 1.0);
                }
            }
        }
    }

    fn draw_clip(&self, frame: &mut Frame, view: &ClipView, size: Size) {
        let c = colors();
        let b = self.bounds(view);
        if b.x + b.width < HEAD || b.x > size.width || b.y + b.height < RULER || b.y > size.height {
            return;
        }
        let quiet = view.clip.mute || !self.open.get(view.row).is_none_or(|o| o.1);
        let color = if quiet { mix(view.color, c.inset, 0.7) } else { view.color };
        rounded(frame, b.position(), b.size(), 4.0, mix(c.surface, color, 0.30));
        let body = self.body(view);
        let clip = Rectangle::new(
            Point::new(b.x.max(HEAD), body.y.max(RULER)),
            Size::new((b.x + b.width).min(size.width) - b.x.max(HEAD), (body.y + body.height).min(size.height) - body.y.max(RULER)),
        );
        if clip.width > 0.0 && clip.height > 0.0 {
            match &view.content {
                Content::Notes(pattern) => self.draw_pattern(frame, view, pattern, body, clip, color),
                Content::Wave { peaks, .. } => {
                    if let Some(peaks) = peaks {
                        self.draw_wave(frame, view, peaks, body, clip, color);
                    }
                    self.draw_fades(frame, view, body, clip, color);
                }
                Content::Curve { automation, spec } => self.draw_curve(frame, view, automation, spec, body, clip, color),
            }
        }
        if body.y > b.y {
            rounded(frame, b.position(), Size::new(b.width, TITLE), 4.0, color);
            let left = b.x.max(HEAD) + 5.0;
            let room = ((b.x + b.width - left) / 6.2).max(0.0) as usize;
            if room > 2 {
                let name: String = view.name.chars().take(room).collect();
                draw_text(frame, name, Point::new(left, b.y + TITLE / 2.0), 10.0, theme::readable_on(color), Place::Left);
            }
        }
        let (edge, width, inside) = if view.selected { (c.text, 1.5, 1.25) } else { (fade(c.canvas, 0.9), 1.0, 0.0) };
        let size = Size::new((b.width - 2.0 * inside).max(0.0), (b.height - 2.0 * inside).max(0.0));
        let path = Path::rounded_rectangle(Point::new(b.x + inside, b.y + inside), size, (4.0 - inside).into());
        frame.stroke(&path, Stroke::default().with_color(edge).with_width(width));
    }

    fn draw_pattern(&self, frame: &mut Frame, view: &ClipView, pattern: &Pattern, body: Rectangle, clip: Rectangle, color: Color) {
        let length = pattern.length().max(1);
        let keys = || pattern.notes.values().flatten().map(|n| n.key);
        let rows: Vec<_> = pattern.notes.iter().filter(|(_, n)| !n.is_empty()).collect();
        let (Some(low), Some(high)) = (keys().min(), keys().max()) else { return };
        let flat = low == high;
        let count = if flat { rows.len() as f32 } else { (high - low) as f32 + 1.0 };
        let height = ((body.height - 6.0) / count).clamp(1.0, 7.0);
        let first = view.clip.offset / length;
        let last = (view.clip.offset + view.clip.length).div_ceil(length);
        let bright = mix(color, colors().text, 0.25);
        for turn in first..last {
            let base = view.clip.start as f64 + turn as f64 * length as f64 - view.clip.offset as f64;
            if turn > first {
                let x = self.x(base);
                line(frame, Point::new(x, body.y), Point::new(x, body.y + body.height), fade(colors().canvas, 0.6), 1.0);
            }
            if self.x(base) > clip.x + clip.width || self.x(base + length as f64) < clip.x {
                continue;
            }
            for (row, (_, notes)) in rows.iter().enumerate() {
                for note in notes.iter() {
                    let from = self.x(base + note.start as f64).max(clip.x);
                    let to = self.x(base + note.end().min(length) as f64).min(clip.x + clip.width);
                    let at = if flat { row as f32 } else { (high - note.key) as f32 };
                    let y = body.y + 3.0 + at / count * (body.height - 6.0);
                    if to > from && y >= clip.y && y + height <= clip.y + clip.height {
                        frame.fill_rectangle(Point::new(from, y), Size::new((to - from - 0.5).max(1.0), height), bright);
                    }
                }
            }
        }
    }

    fn draw_fades(&self, frame: &mut Frame, view: &ClipView, body: Rectangle, clip: Rectangle, color: Color) {
        let Content::Wave { sound, .. } = &view.content else { return };
        let stroke = Stroke::default().with_color(mix(color, colors().text, 0.6)).with_width(1.3);
        let (low, high) = (body.y + body.height - 1.0, body.y + 1.0);
        let mut slope = |quiet: f32, loud: f32| {
            let y = |x: f32| low + (high - low) * ((x - quiet) / (loud - quiet)).clamp(0.0, 1.0);
            let (a, b) = (quiet.min(loud).max(clip.x), quiet.max(loud).min(clip.x + clip.width));
            if b > a + 1.0 {
                frame.stroke(&Path::line(Point::new(a, y(a)), Point::new(b, y(b))), stroke);
            }
        };
        let (start, end) = (self.x(view.clip.start as f64), self.x(view.clip.end() as f64));
        if sound.fade_in > 0 {
            slope(start, start + sound.fade_in as f32 * self.scale);
        }
        if sound.fade_out > 0 {
            slope(end, end - sound.fade_out as f32 * self.scale);
        }
        for at in self.fade_points(view).into_iter().flatten().filter(|_| view.selected) {
            if at.x > clip.x - 4.0 && at.x < clip.x + clip.width + 4.0 {
                frame.fill(&Path::circle(at, 4.0), colors().text);
            }
        }
    }

    fn draw_wave(&self, frame: &mut Frame, view: &ClipView, peaks: &Peaks, body: Rectangle, clip: Rectangle, color: Color) {
        let Content::Wave { frames_per_tick, frames, gain, sound, .. } = &view.content else { return };
        let bright = mix(color, colors().text, 0.25);
        let middle = body.y + body.height / 2.0;
        let half = body.height / 2.0 - 2.0;
        let at = |x: f32| (self.tick(x) - view.clip.start as f64 + view.clip.offset as f64) * frames_per_tick;
        let mut x = clip.x.floor();
        while x < clip.x + clip.width {
            let (a, b) = if sound.reverse { (frames - at(x + 1.0), frames - at(x)) } else { (at(x), at(x + 1.0)) };
            let (low, high) = if b > 0.0 && a < *frames { peaks.between(a, b) } else { (0.0, 0.0) };
            let top = (middle - (high * gain).min(1.0) * half).max(clip.y);
            let bottom = (middle - (low * gain).max(-1.0) * half).min(clip.y + clip.height);
            if x >= clip.x && bottom > top {
                frame.fill_rectangle(Point::new(x, top), Size::new(1.0, (bottom - top).max(1.0)), bright);
            }
            x += 1.0;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_curve(
        &self,
        frame: &mut Frame,
        view: &ClipView,
        automation: &Automation,
        spec: &ParamSpec,
        body: Rectangle,
        clip: Rectangle,
        color: Color,
    ) {
        let c = colors();
        let y = |unit: f32| body.y + 5.0 + (1.0 - unit) * (body.height - 10.0);
        let inside = |x: f32| self.tick(x) - view.clip.start as f64 + view.clip.offset as f64;
        let bright = mix(color, c.text, 0.3);
        let path = Path::new(|b| {
            let mut x = clip.x;
            b.move_to(Point::new(x, y(spec.to_unit(automation.value_at(inside(x))))));
            while x < clip.x + clip.width {
                x = (x + 2.0).min(clip.x + clip.width);
                b.line_to(Point::new(x, y(spec.to_unit(automation.value_at(inside(x))))));
            }
        });
        frame.stroke(&path, Stroke::default().with_color(bright).with_width(1.8));
        let shown = |at: &Point| at.x > clip.x - 2.0 && at.x < clip.x + clip.width + 2.0;
        let hides = automation.is_dense(CROWDED / self.scale as f64);
        for (index, point) in automation.points.iter().enumerate().filter(|_| !hides) {
            let at = self.point_at(view, body, point.tick, spec.to_unit(point.value));
            if shown(&at) {
                frame.fill(&Path::circle(at, 4.0), bright);
                frame.fill(&Path::circle(at, 2.0), c.inset);
            }
            if let Some(middle) = self.middle(view, index).filter(shown) {
                frame.stroke(&Path::circle(middle, 3.0), Stroke::default().with_color(fade(bright, 0.8)).with_width(1.0));
            }
        }
    }

    fn flag(&self, marker: &Marker) -> Rectangle {
        let width = marker.name.chars().count() as f32 * 6.2 + 10.0;
        Rectangle::new(Point::new(self.x(marker.tick as f64), 3.0), Size::new(width, 15.0))
    }

    fn marker_under(&self, at: Point) -> Option<&Marker> {
        self.markers.iter().rev().find(|m| at.x > HEAD && self.flag(m).contains(at))
    }

    fn draw_markers(&self, frame: &mut Frame, size: Size) {
        let c = colors();
        let away = self.away(size).map(|a| a.0);
        for marker in &self.markers {
            let flag = self.flag(marker);
            if flag.x + flag.width < HEAD || flag.x > size.width {
                continue;
            }
            let left = flag.x.max(HEAD);
            let area = Rectangle::new(Point::new(left, flag.y), Size::new(flag.x + flag.width - left, flag.height));
            rounded(frame, area.position(), area.size(), 3.0, c.midi);
            if flag.x >= HEAD {
                line(frame, Point::new(flag.x, 0.0), Point::new(flag.x, size.height), fade(c.midi, 0.6), 1.0);
                if !away.is_some_and(|away| away.intersects(&area)) {
                    draw_text(frame, marker.name.clone(), Point::new(flag.x + 5.0, 10.5), 10.5, theme::readable_on(c.midi), Place::Left);
                }
            }
        }
    }

    fn draw_heads(&self, frame: &mut Frame, size: Size) {
        let c = colors();
        let area = Rectangle::new(Point::new(0.0, RULER), Size::new(HEAD, size.height - RULER));
        frame.with_clip(area, |frame| {
            for (row, lane) in self.lanes.iter().enumerate() {
                let y = self.y(row);
                if y + self.lane_height < RULER || y > size.height {
                    continue;
                }
                frame.fill_rectangle(Point::new(0.0, y + 1.0), Size::new(3.0, self.lane_height - 2.0), rgb(lane.color));
                let (parent, heard) = self.open.get(row).copied().unwrap_or((false, !lane.mute));
                let left = if parent || lane.inside { 24.0 } else { 12.0 };
                let middle = y + self.lane_height / 2.0;
                let name: String = lane.name.chars().take(if left > 12.0 { 11 } else { 14 }).collect();
                let color = if heard { c.text } else { c.faint };
                draw_text(frame, name, Point::new(left, middle), 12.0, color, Place::Left);
                if parent {
                    let (a, b, d) = if lane.folded { ((10.0, -4.0), (15.0, 0.0), (10.0, 4.0)) } else { ((8.0, -2.0), (12.0, 3.0), (16.0, -2.0)) };
                    let at = |p: (f32, f32)| Point::new(p.0, middle + p.1);
                    line(frame, at(a), at(b), c.soft, 1.5);
                    line(frame, at(b), at(d), c.soft, 1.5);
                }
                if lane.locked {
                    draw_text(frame, "locked", Point::new(left, middle + 13.0), 9.0, c.warm, Place::Left);
                }
                let light = Point::new(HEAD - 16.0, middle);
                frame.fill(&Path::circle(light, 5.0), if lane.mute { c.line } else if heard { c.accent } else { fade(c.accent, 0.4) });
                line(frame, Point::new(0.0, y + self.lane_height), Point::new(HEAD, y + self.lane_height), c.line_soft, 1.0);
            }
        });
    }
}

impl canvas::Program<Message> for Lanes {
    type State = LanesState;

    fn update(
        &self,
        state: &mut LanesState,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let send = |act: SongAct| canvas::Action::publish(Message::Song(act)).and_capture();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if self.is_on_away(bounds, cursor) => {
                Some(send(SongAct::ToPlayhead))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if self.tool == Tool::Launch => {
                let at = cursor.position_in(bounds)?;
                if at.x < HEAD {
                    return Some(self.press(state, at).map_or_else(canvas::Action::capture, send));
                }
                let act = match self.under(at) {
                    _ if at.y < RULER => LaunchAct::Scene(self.tick(at.x).max(0.0) as Tick),
                    Some(view) => LaunchAct::Clip(view.clip.id),
                    None => LaunchAct::StopLane(self.lanes.get(usize::try_from(self.row(at.y)).ok()?)?.id),
                };
                Some(canvas::Action::publish(Message::Launch(act)).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let at = cursor.position_in(bounds)?;
                let act = match button {
                    mouse::Button::Left => self.press(state, at),
                    mouse::Button::Right => self.press_right(state, at, cursor.position()?),
                    mouse::Button::Middle => {
                        state.drag = self.hold(at);
                        None
                    }
                    _ => return None,
                };
                Some(act.map_or_else(canvas::Action::capture, send))
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if matches!(state.drag, Drag::None) {
                    return None;
                }
                let at = *position - Vector::new(bounds.x, bounds.y);
                Some(self.drag(state, at).map_or_else(|| canvas::Action::request_redraw().and_capture(), send))
            }
            Event::Mouse(mouse::Event::ButtonReleased(_)) => {
                match std::mem::take(&mut state.drag) {
                    Drag::None => None,
                    Drag::Loop { from, moved: false, screen } => Some(send(SongAct::RulerMenu(from, screen))),
                    Drag::Erase { spot: Some((_, lane, start, screen)), .. } => Some(send(SongAct::AddMenu(lane, start, screen))),
                    _ => Some(send(SongAct::Done)),
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = cursor.position_in(bounds)?;
                let (x, y) = scroll_lines(delta);
                let sideways = |lines: f32| SongAct::Scroll { ticks: -(lines * 60.0 / self.scale) as f64, lanes: 0.0 };
                Some(send(if state.modifiers.command() {
                    SongAct::Zoom { factor: 1.15f32.powf(y), tick: self.tick(at.x) }
                } else if state.modifiers.alt() {
                    SongAct::LaneHeight(1.1f32.powf(y))
                } else if state.modifiers.shift() {
                    sideways(if x == 0.0 { y } else { x })
                } else if x != 0.0 {
                    sideways(x)
                } else {
                    SongAct::Scroll { ticks: 0.0, lanes: -y }
                }))
            }
            _ => None,
        }
    }

    fn draw(&self, state: &LanesState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let size = bounds.size();
        let clips = |frame: &mut Frame| {
            let area = Rectangle::new(Point::new(HEAD, RULER), Size::new(size.width - HEAD, size.height - RULER));
            frame.with_clip(area, |frame| {
                for view in &self.clips {
                    self.draw_clip(frame, view, size);
                }
            });
        };
        let ruler = |frame: &mut Frame| {
            frame.fill_rectangle(Point::ORIGIN, Size::new(HEAD, size.height), c.panel);
            line(frame, Point::new(HEAD, 0.0), Point::new(HEAD, size.height), c.line, 1.0);
            let ruler = Rectangle::new(Point::new(HEAD, 0.0), Size::new(size.width - HEAD, RULER));
            let covered: Vec<Rectangle> = self.markers.iter().map(|m| self.flag(m)).chain(self.away(size).map(|a| a.0)).collect();
            draw_ruler(frame, ruler, &self.meters, self.from, self.scale, &covered);
            self.draw_markers(frame, size);
            if let Some((from, to)) = self.loop_region {
                let (a, b) = (self.x(from as f64).max(HEAD), self.x(to as f64).max(HEAD));
                frame.fill_rectangle(Point::new(a, 0.0), Size::new(b - a, RULER), fade(c.accent, 0.28));
                frame.fill_rectangle(Point::new(a, RULER), Size::new(b - a, size.height), fade(c.accent, 0.05));
            }
        };
        let steps: [&dyn Fn(&mut Frame); 4] =
            [&|frame| self.draw_grid(frame, size), &clips, &ruler, &|frame| self.draw_heads(frame, size)];
        let mut drawn = state.layers.draw(fingerprint((self.key_of(), self.away(size).map(|a| a.0.x.to_bits()))), renderer, size, &steps);
        let mut frame = Frame::new(renderer, size);
        if let Some(x) = self.playhead.map(|t| self.x(t)).filter(|x| *x >= HEAD) {
            let color = if self.song_mode { c.accent } else { c.faint };
            line(&mut frame, Point::new(x, 0.0), Point::new(x, size.height), color, 1.5);
        }
        for (view, look) in self.launched.iter().filter_map(|(id, l)| Some((self.clips.iter().find(|v| v.clip.id == *id)?, l))) {
            let b = self.bounds(view);
            let left = b.x.max(HEAD);
            let area = Rectangle::new(Point::new(left, b.y), Size::new((b.x + b.width - left).max(0.0), b.height));
            if area.width < 1.0 || b.y < RULER {
                continue;
            }
            let (color, part) = match look {
                LaunchLook::Waiting => (c.warm, None),
                LaunchLook::Playing(part) => (c.accent, Some(*part)),
                LaunchLook::Stopping(part) => (c.danger, Some(*part)),
            };
            let outline = Path::rounded_rectangle(area.position(), area.size(), 4.0.into());
            frame.stroke(&outline, Stroke::default().with_color(color).with_width(2.5));
            if let Some(x) = part.map(|p| b.x + p * b.width).filter(|x| *x > HEAD) {
                line(&mut frame, Point::new(x, b.y), Point::new(x, b.y + b.height), color, 2.0);
            }
        }
        if let Drag::Band { from, to, .. } = &state.drag {
            draw_band(&mut frame, *from, *to);
        }
        self.draw_away(&mut frame, size);
        drawn.push(frame.into_geometry());
        drawn
    }

    fn mouse_interaction(&self, state: &LanesState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        match &state.drag {
            Drag::Move { .. } | Drag::Pan { .. } | Drag::Point { .. } | Drag::Fade { .. } => return mouse::Interaction::Grabbing,
            Drag::End { .. } | Drag::Start { .. } | Drag::Slip { .. } => return mouse::Interaction::ResizingHorizontally,
            _ => {}
        }
        let Some(at) = cursor.position_in(bounds) else { return mouse::Interaction::default() };
        if at.y < RULER || at.x < HEAD || self.tool == Tool::Launch {
            return mouse::Interaction::Pointer;
        }
        if self.tool == Tool::Hand {
            return mouse::Interaction::Grab;
        }
        let Some(view) = self.under(at) else { return mouse::Interaction::Crosshair };
        if self.is_locked(view) {
            return mouse::Interaction::NotAllowed;
        }
        if self.tool == Tool::Cut {
            return mouse::Interaction::Crosshair;
        }
        if self.tool == Tool::Slip {
            return mouse::Interaction::ResizingHorizontally;
        }
        if self.fade_under(view, at).is_some() {
            return mouse::Interaction::Pointer;
        }
        if self.point_under(view, at).is_some() || self.bend_under(view, at).is_some() {
            return mouse::Interaction::Pointer;
        }
        let b = self.bounds(view);
        let edge = EDGE.min(b.width / 4.0);
        if at.x > b.x + b.width - edge || at.x < b.x + edge {
            mouse::Interaction::ResizingHorizontally
        } else {
            mouse::Interaction::Grab
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Brush(pub ClipSource, pub String);

impl std::fmt::Display for Brush {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}

impl App {
    pub fn source_name(&self, source: ClipSource) -> (String, Color) {
        let project = self.project();
        match source {
            ClipSource::Pattern(id) => project.pattern(id).map(|p| (p.name.clone(), rgb(p.color))),
            ClipSource::Audio { sample, .. } => {
                project.sample(sample).map(|s| (s.name.clone(), rgb(zestloops_model::edit::color(sample.0 as usize))))
            }
            ClipSource::Automation(id) => project.automation(id).map(|a| (a.name.clone(), rgb(a.color))),
        }
        .unwrap_or_else(|| ("Missing".into(), colors().muted))
    }

    pub fn brushes(&self) -> Vec<Brush> {
        let project = self.project();
        let track = project.master().id;
        let patterns = project.patterns.iter().map(|p| ClipSource::Pattern(p.id));
        let automations = project.automations.iter().map(|a| ClipSource::Automation(a.id));
        let samples = project.samples.iter().map(|s| {
            let mut sources = std::iter::once(self.song.brush).chain(project.clips.iter().map(|c| c.source));
            let known = sources.find(|source| matches!(source, ClipSource::Audio { sample, .. } if *sample == s.id));
            known.unwrap_or(ClipSource::audio(s.id, track))
        });
        let all = patterns.chain(samples).chain(automations);
        all.map(|source| Brush(source, self.source_name(source).0)).collect()
    }

    pub fn brush_length(&self) -> Tick {
        let project = self.project();
        match self.song.brush {
            ClipSource::Audio { sample: id, sound, .. } => match self.samples.bank.get(&id) {
                Some(sample) => crate::edit::sample_ticks(sample.seconds() / self.clip_playback(id, &sound).time, project.bpm),
                None => project.meter.ticks_per_bar(),
            },
            source => project.clip_length(source),
        }
    }

    fn content(&self, clip: &Clip) -> Option<Content> {
        let project = self.project();
        Some(match clip.source {
            ClipSource::Pattern(id) => Content::Notes(project.pattern(id)?.clone()),
            ClipSource::Audio { sample, gain, sound, .. } => {
                let known = self.samples.bank.get(&sample);
                let rate = known.map_or(48_000.0, |s| s.rate as f64) * self.clip_playback(sample, &sound).time;
                Content::Wave {
                    peaks: self.samples.peaks.get(&sample).cloned(),
                    frames_per_tick: 60.0 / project.bpm / TICKS_PER_QUARTER as f64 * rate,
                    frames: known.map_or(0.0, |s| s.len() as f64),
                    gain,
                    sound,
                }
            }
            ClipSource::Automation(id) => {
                let automation = project.automation(id)?.clone();
                let spec = self.automation_spec(&automation);
                Content::Curve { automation, spec }
            }
        })
    }

    pub fn automation_spec(&self, automation: &Automation) -> ParamSpec {
        crate::params::get(self.project(), &self.controller.plugins, &automation.target)
            .map_or(ParamSpec::linear("", "", (0.0, 1.0), 0.0, ""), |p| p.spec)
    }

    pub fn lanes(&self) -> Lanes {
        let v = &self.song;
        let project = self.project();
        let lanes: Vec<Lane> = project.lanes.iter().filter(|l| project.is_lane_shown(l.id)).cloned().collect();
        let open = lanes.iter().map(|l| (project.has_inside(l.id), project.is_lane_heard(l.id))).collect();
        let clips = project.clips.iter().filter_map(|clip| {
            let row = lanes.iter().position(|l| l.id == clip.lane)?;
            let (name, color) = self.source_name(clip.source);
            Some(ClipView {
                clip: *clip,
                row,
                name,
                color,
                selected: v.selected.contains(&clip.id),
                content: self.content(clip)?,
            })
        });
        let clips = clips.collect();
        Lanes {
            open,
            lanes,
            clips,
            from: v.from,
            scale: v.scale,
            top: v.top,
            lane_height: v.lane_height,
            grid: v.snap.ticks(project.meter),
            tool: v.tool,
            snap: v.snap,
            meters: project.meter_map(),
            playhead: (self.song_mode && !self.launches_alone()).then(|| self.tick()),
            launched: self.launch_looks(),
            loop_region: project.loop_region,
            markers: project.markers.clone(),
            brush_length: self.brush_length().max(1),
            song_mode: self.song_mode,
            revision: fingerprint((self.history.revision(), self.history.generation())),
        }
    }

    pub fn drop_on_song(&mut self, at: Point, load: Load) -> Task<Message> {
        let lanes = self.lanes();
        let tick = lanes.near(lanes.tick(at.x), lanes.grid).max(0) as Tick;
        let row = usize::try_from(lanes.row(at.y)).ok();
        let lane = row.and_then(|row| lanes.lanes.get(row)).filter(|l| !l.locked).map(|l| l.id);
        match (load, lane) {
            (Load::Sound(path), lane) => self.place_sample(path, Some(tick as f64), lane),
            (Load::Clip(source), Some(lane)) => {
                self.song.brush = source;
                let task = self.song_act(SongAct::Add { lane, start: tick });
                self.history.end_gesture();
                task
            }
            _ => Task::none(),
        }
    }

    pub fn song_view(&self) -> Element<'_, Message> {
        let c = colors();
        let v = &self.song;
        let project = self.project();
        let lanes = self.lanes();
        let tool = |name: &str, hint: &str, tool: Tool| {
            icon_button(name, hint, if v.tool == tool { Look::On } else { Look::Plain }, Some(Message::Song(SongAct::Tool(tool))))
        };
        let brushes = self.brushes();
        let brush = brushes.iter().find(|b| b.0 == v.brush).cloned();
        let room = self.main_width();
        let small = room < 780.0;
        let name = |text: &'static str| label(if small { "" } else { text }, SMALL, c.muted);
        let arrangement = if small || project.arrangements.is_empty() { "Song".to_string() } else { project.arrangement.clone() };
        let loops = match project.loop_region {
            Some((from, to)) => {
                let map = project.meter_map();
                let what = if self.record_audio && self.settings.punches { "Record" } else { "Loop" };
                match map.bar_number(to as f64) - map.bar_number(from as f64) {
                    1 => format!("{what} 1 bar"),
                    count => format!("{what} {count} bars"),
                }
            }
            None if room < 860.0 => String::new(),
            None if v.selected.len() == 1 => "Double-click the title of the clip to open it".into(),
            None => "Right-drag on the ruler to loop a part".into(),
        };
        let on = |on: bool| if on { Look::On } else { Look::Raised };
        let act = |act: LaunchAct| Some(Message::Launch(act));
        let placing: Element<Message> = if v.tool == Tool::Launch {
            row![
                name("Start at"),
                choose(vec![Snap::Off, Snap::Beat, Snap::Bar], Some(self.launches.snap), 104, |s| Message::Launch(LaunchAct::Snap(s))),
                tip(text_button("Pads", on(self.launches.pads), act(LaunchAct::Pads)), "MIDI notes from C2 on start clips: eight for each song track"),
                tip(text_button("Keep", on(self.launches.keeps), act(LaunchAct::Keep)), "Keep what you play as a new arrangement"),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
        } else {
            row![
                name("Place"),
                choose(brushes, brush, if small { 130 } else { 190 }, |b| Message::Song(SongAct::Brush(b.0))),
                name("Snap"),
                choose(Snap::ALL.to_vec(), Some(v.snap), 104, |s| Message::Song(SongAct::Snap(s))),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
        };
        let along = ScrollBar {
            from: v.from,
            per_pixel: 1.0 / v.scale as f64,
            whole: project.song_length() as f64,
            room: 0.5,
            inset: HEAD,
            to: |from| Message::Song(SongAct::ScrollTo(from)),
        };
        let bar = row![
            crate::kit::menu_button(crate::kit::chip("song", arrangement), "Arrangements", |at| Message::OpenPopup(Popup::Arrangement, at)),
            tool("pencil", "Place clips", Tool::Draw),
            tool("select", "Select clips", Tool::Select),
            tool("hand", "Drag the view. The middle mouse button does this with every tool", Tool::Hand),
            tool("cut", "Cut clips", Tool::Cut),
            tool("slip", "Move what is inside a clip without moving the clip", Tool::Slip),
            tool("launch", "Start and stop clips live. Click the ruler to start all clips there", Tool::Launch),
            space::horizontal().width(4),
            placing,
            space::horizontal(),
            label(loops, SMALL, c.muted),
            small_icon("close", "Remove the loop", Look::Plain, project.loop_region.map(|_| Message::Song(SongAct::Loop(None)))),
            icon_button(
                "cross",
                "Fade audio clips into each other where they overlap",
                if project.crossfade { Look::On } else { Look::Plain },
                Some(Message::Song(SongAct::Crossfade)),
            ),
            crate::kit::menu_button(crate::kit::chip("plus", "Add"), "Automation, a song track or a marker", |at| Message::OpenPopup(Popup::AddToSong(None), at)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        column![
            container(bar).padding([6, 10]).width(Length::Fill),
            self.drop_zone(Spot::Song, canvas::Canvas::new(lanes).width(Length::Fill).height(Length::Fill)),
            along.view(),
        ]
        .into()
    }

    pub fn clip_popup(&mut self, id: ClipId, at: Point) {
        if !self.song.selected.contains(&id) {
            self.song.selected = [id].into();
        }
        self.open_popup(Popup::Clip(id), at);
    }
}
