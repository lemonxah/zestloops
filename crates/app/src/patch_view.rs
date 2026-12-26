use iced::widget::canvas::{self, Event, Frame, Geometry, Path, Stroke};
use iced::widget::{column, container, row, scrollable, space};
use iced::{Alignment, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, Vector, keyboard, mouse};
use zeststepper_engine::controller::PART;
use zeststepper_engine::PluginOwner;
use zeststepper_model::patch::{PATCH_IN, PATCH_OUT, part_param, Part, Patch, Wire};
use zeststepper_model::{Device, ParamOwner, ParamTarget};

use crate::app::{App, Focus};
use crate::device_view::param_cell;
use crate::edit::DEFAULT_PART;
use crate::pads::{PadAct, part_title};
use crate::kit::{Place, SMALL, chip, draw_text, icon_button, label, line, menu_button, rounded, text_button};
use crate::message::{DeviceChoice, Message, PatchAct, Popup};
use crate::notes::key_name;
use crate::params;
use crate::theme::{self, Look, border, colors, fade};

const WIDE: f32 = 134.0;
const TALL: f32 = 46.0;
const END: f32 = 58.0;
const PORT: f32 = 5.0;
const NEAR: f32 = 11.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Pick {
    #[default]
    Nothing,
    Part(u32),
    Wire(Wire),
}

pub fn param_owner(owner: PluginOwner) -> ParamOwner {
    match owner {
        PluginOwner::Channel(id) | PluginOwner::ChannelPart(id, _) => ParamOwner::Channel(id),
        PluginOwner::Slot(id) | PluginOwner::SlotPart(id, _) => ParamOwner::Slot(id),
    }
}

pub fn target_in(owner: PluginOwner, param: &str) -> ParamTarget {
    let param = owner.part().map_or_else(|| param.to_string(), |part| part_param(part, param));
    params::target(param_owner(owner), &param)
}

struct Box_ {
    id: u32,
    at: Point,
    size: Size,
    name: String,
    detail: String,
    color: Color,
    takes: bool,
    has_key: bool,
    gives: bool,
    is_on: bool,
}

impl Box_ {
    fn input(&self) -> Point {
        Point::new(self.at.x, self.at.y + if self.has_key { TALL * 0.3 } else { TALL * 0.5 })
    }

    fn key(&self) -> Point {
        Point::new(self.at.x, self.at.y + TALL * 0.75)
    }

    fn output(&self) -> Point {
        Point::new(self.at.x + self.size.width, self.at.y + TALL * 0.5)
    }

    fn holds(&self, at: Point) -> bool {
        Rectangle::new(self.at, self.size).expand(4.0).contains(at)
    }
}

pub struct Board {
    boxes: Vec<Box_>,
    wires: Vec<Wire>,
    pick: Pick,
    color: Color,
}

#[derive(Debug, Clone, Copy, Default)]
enum Drag {
    #[default]
    None,
    Part(u32, Vector),
    Wire(u32),
    View(Point, Vector),
}

#[derive(Default)]
pub struct BoardState {
    drag: Drag,
    view: Vector,
    at: Point,
    was_moved: bool,
}

fn bend(from: Point, to: Point) -> [Point; 4] {
    let pull = ((to.x - from.x).abs() * 0.5).max(28.0);
    [from, Point::new(from.x + pull, from.y), Point::new(to.x - pull, to.y), to]
}

fn along([a, b, c, d]: [Point; 4], t: f32) -> Point {
    let u = 1.0 - t;
    let part = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
    Point::new(part(a.x, b.x, c.x, d.x), part(a.y, b.y, c.y, d.y))
}

impl Board {
    fn find(&self, id: u32) -> Option<&Box_> {
        self.boxes.iter().find(|b| b.id == id)
    }

    fn ends(&self, wire: &Wire) -> Option<(Point, Point)> {
        let to = self.find(wire.to)?;
        Some((self.find(wire.from)?.output(), if wire.key { to.key() } else { to.input() }))
    }

    fn wire_under(&self, at: Point) -> Option<Wire> {
        let near = |wire: &&Wire| {
            let Some((from, to)) = self.ends(wire) else { return false };
            (0..=32).any(|i| along(bend(from, to), i as f32 / 32.0).distance(at) < 9.0)
        };
        self.wires.iter().find(near).copied()
    }

    fn target(&self, from: u32, at: Point) -> Option<Wire> {
        let to = self.boxes.iter().rev().find(|b| b.takes && (b.holds(at) || b.input().distance(at) < NEAR))?;
        let key = to.has_key && to.key().distance(at) < to.input().distance(at);
        Some(Wire { from, to: to.id, key })
    }

    fn press(&self, state: &mut BoardState, at: Point) -> Option<PatchAct> {
        if let Some(from) = self.boxes.iter().rev().find(|b| b.gives && b.output().distance(at) < NEAR) {
            state.drag = Drag::Wire(from.id);
            return None;
        }
        for to in self.boxes.iter().rev().filter(|b| b.takes) {
            for (port, key) in [(to.input(), false), (to.key(), true)] {
                if key && !to.has_key || port.distance(at) >= NEAR {
                    continue;
                }
                let wire = *self.wires.iter().rev().find(|w| w.to == to.id && w.key == key)?;
                state.drag = Drag::Wire(wire.from);
                return Some(PatchAct::Cut(wire));
            }
        }
        if let Some(part) = self.boxes.iter().rev().find(|b| b.holds(at)) {
            if part.id <= PATCH_OUT {
                return Some(PatchAct::Pick(Pick::Nothing));
            }
            state.drag = Drag::Part(part.id, at - part.at);
            return Some(PatchAct::Pick(Pick::Part(part.id)));
        }
        if let Some(wire) = self.wire_under(at) {
            return Some(PatchAct::Pick(Pick::Wire(wire)));
        }
        state.drag = Drag::View(at + state.view, state.view);
        Some(PatchAct::Pick(Pick::Nothing))
    }
}

fn send(act: PatchAct) -> canvas::Action<Message> {
    canvas::Action::publish(Message::Patch(act)).and_capture()
}

impl canvas::Program<Message> for Board {
    type State = BoardState;

    fn update(&self, state: &mut BoardState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<Message>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let at = cursor.position_in(bounds)? - state.view;
                (state.at, state.was_moved) = (at, false);
                if *button == mouse::Button::Left {
                    return Some(self.press(state, at).map_or_else(canvas::Action::capture, send));
                }
                if *button != mouse::Button::Right {
                    return None;
                }
                let place = cursor.position()?;
                let part = self.boxes.iter().rev().find(|b| b.id > PATCH_OUT && b.holds(at));
                let pick = part.map(|b| Pick::Part(b.id)).or_else(|| self.wire_under(at).map(Pick::Wire))?;
                Some(send(PatchAct::Menu(pick, place)))
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let raw = *position - Vector::new(bounds.x, bounds.y);
                state.at = raw - state.view;
                match state.drag {
                    Drag::Part(id, grab) => {
                        let to = state.at - grab;
                        state.was_moved = true;
                        Some(send(PatchAct::Move(id, (to.x.max(0.0), to.y.max(0.0)))))
                    }
                    Drag::Wire(_) => Some(canvas::Action::request_redraw().and_capture()),
                    Drag::View(from, view) => {
                        state.view = view + (raw - from);
                        state.view = Vector::new(state.view.x.min(0.0), state.view.y.min(0.0));
                        Some(canvas::Action::request_redraw().and_capture())
                    }
                    Drag::None => None,
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => match std::mem::take(&mut state.drag) {
                Drag::Part(..) if state.was_moved => Some(send(PatchAct::Done)),
                Drag::Wire(from) => {
                    let wire = self.target(from, state.at);
                    Some(wire.map_or_else(|| canvas::Action::request_redraw().and_capture(), |w| send(PatchAct::Connect(w))))
                }
                _ => None,
            },
            Event::Keyboard(keyboard::Event::ModifiersChanged(_)) => None,
            _ => None,
        }
    }

    fn draw(&self, state: &BoardState, renderer: &Renderer, _: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let size = bounds.size();
        let mut back = Frame::new(renderer, size);
        rounded(&mut back, Point::ORIGIN, size, 6.0, c.inset);
        let mut frame = Frame::new(renderer, size);
        frame.with_clip(Rectangle::with_size(size), |frame| {
            let step = 24.0;
            let start = |offset: f32| offset.rem_euclid(step);
            let mut x = start(state.view.x);
            while x < size.width {
                line(frame, Point::new(x, 0.0), Point::new(x, size.height), fade(c.line_soft, 0.4), 1.0);
                x += step;
            }
            let mut y = start(state.view.y);
            while y < size.height {
                line(frame, Point::new(0.0, y), Point::new(size.width, y), fade(c.line_soft, 0.4), 1.0);
                y += step;
            }
            frame.translate(state.view);
            let draw_wire = |frame: &mut Frame, from: Point, to: Point, color: Color, width: f32| {
                let [a, b, c, d] = bend(from, to);
                let path = Path::new(|p| {
                    p.move_to(a);
                    p.bezier_curve_to(b, c, d);
                });
                frame.stroke(&path, Stroke::default().with_color(color).with_width(width));
            };
            for wire in &self.wires {
                let Some((from, to)) = self.ends(wire) else { continue };
                let is_picked = self.pick == Pick::Wire(*wire);
                let color = if is_picked { c.text } else if wire.key { c.warm } else { fade(self.color, 0.8) };
                draw_wire(frame, from, to, color, if is_picked { 3.0 } else { 2.0 });
            }
            if let Drag::Wire(from) = state.drag
                && let Some(from) = self.find(from)
            {
                draw_wire(frame, from.output(), state.at, c.text, 2.0);
            }
            let hover = cursor.position_in(bounds).map(|p| p - state.view);
            for part in &self.boxes {
                let is_picked = self.pick == Pick::Part(part.id);
                let edge = if is_picked { self.color } else { c.line };
                rounded(frame, part.at, part.size, 6.0, edge);
                let inside = Size::new(part.size.width - 2.0, part.size.height - 2.0);
                rounded(frame, part.at + Vector::new(1.0, 1.0), inside, 5.0, c.raised);
                let color = if part.is_on { c.text } else { c.faint };
                if part.id > PATCH_OUT {
                    rounded(frame, part.at + Vector::new(9.0, 10.0), Size::new(3.0, TALL - 20.0), 1.5, if part.is_on { part.color } else { c.line });
                    draw_text(frame, part.name.clone(), part.at + Vector::new(19.0, 16.0), 12.0, color, Place::Left);
                    draw_text(frame, part.detail.clone(), part.at + Vector::new(19.0, 32.0), 10.0, c.muted, Place::Left);
                } else {
                    draw_text(frame, part.name.clone(), part.at + Vector::new(END / 2.0, TALL / 2.0), 12.0, c.soft, Place::Center);
                }
                let mut port = |at: Point, color: Color| {
                    let is_hot = hover.is_some_and(|h| h.distance(at) < NEAR);
                    frame.fill(&Path::circle(at, if is_hot { PORT + 2.0 } else { PORT }), color);
                    frame.fill(&Path::circle(at, PORT - 2.5), c.inset);
                };
                if part.takes {
                    port(part.input(), self.color);
                }
                if part.has_key {
                    port(part.key(), c.warm);
                }
                if part.gives {
                    port(part.output(), self.color);
                }
            }
        });
        vec![back.into_geometry(), frame.into_geometry()]
    }

    fn mouse_interaction(&self, state: &BoardState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let Some(at) = cursor.position_in(bounds).map(|p| p - state.view) else { return mouse::Interaction::default() };
        match state.drag {
            Drag::Part(..) | Drag::View(..) => mouse::Interaction::Grabbing,
            Drag::Wire(_) => mouse::Interaction::Crosshair,
            Drag::None if self.boxes.iter().any(|b| b.gives && b.output().distance(at) < NEAR) => mouse::Interaction::Crosshair,
            Drag::None if self.boxes.iter().any(|b| b.id > PATCH_OUT && b.holds(at)) => mouse::Interaction::Grab,
            Drag::None if self.wire_under(at).is_some() => mouse::Interaction::Pointer,
            Drag::None => mouse::Interaction::default(),
        }
    }
}

fn detail(part: &Part) -> String {
    let mix = &part.mix;
    if !mix.on {
        return "Off".into();
    }
    if part.plays && mix.low == mix.high {
        return key_name(mix.low as u8);
    }
    if part.plays && (mix.low > 0.0 || mix.high < 127.0) {
        return format!("{} to {}", key_name(mix.low as u8), key_name(mix.high as u8));
    }
    if part.plays && mix.keys != 0.0 {
        return format!("{:+} semitones", mix.keys);
    }
    if !part.plays && mix.mix < 1.0 {
        return format!("Mix {:.0}%", mix.mix * 100.0);
    }
    String::new()
}

impl App {
    pub fn open_owner(&self) -> Option<PluginOwner> {
        let slot = self.slot.filter(|id| self.project().slot(*id).is_some()).map(PluginOwner::Slot);
        slot.or_else(|| self.channel.map(PluginOwner::Channel))
    }

    pub fn open_patch(&self) -> Option<(PluginOwner, &Patch)> {
        let owner = self.open_owner()?;
        match owner.device(self.project())? {
            Device::Patch(patch) => Some((owner, patch)),
            _ => None,
        }
    }

    pub fn picked_part(&self) -> Option<PluginOwner> {
        let (owner, patch) = self.open_patch()?;
        match self.pick {
            Pick::Part(id) if patch.part(id).is_some() => Some(owner.with_part(id)),
            _ => None,
        }
    }

    pub fn change_patch<R>(&mut self, name: &str, is_drag: bool, change: impl FnOnce(&mut Patch) -> R) -> Option<R> {
        let (owner, _) = self.open_patch()?;
        let change = |p: &mut zeststepper_model::Project| match owner.device_mut(p) {
            Some(Device::Patch(patch)) => Some(change(patch)),
            _ => None,
        };
        if is_drag { self.drag_edit("patch", name, change) } else { self.edit(name, change) }
    }

    pub fn add_part(&mut self, choice: &DeviceChoice, plays: bool) {
        let Some((_, device)) = self.device_of(choice) else { return };
        let pick = self.pick;
        let new = self.change_patch("Add to the patch", false, |patch| {
            let place = free_place(patch, pick, plays);
            let id = patch.add(device, plays, place)?;
            let first = |id: u32| patch.wires.iter().find(|w| w.from == id && !w.key).copied();
            match pick {
                _ if plays => {}
                Pick::Wire(wire) => patch.insert(id, wire),
                Pick::Part(part) if first(part).is_some() => {
                    first(part).into_iter().for_each(|wire| patch.insert(id, wire));
                }
                _ => {
                    let last: Vec<Wire> = patch.wires.iter().filter(|w| w.to == PATCH_OUT).copied().collect();
                    last.into_iter().for_each(|wire| patch.insert(id, wire));
                }
            }
            patch.make_room();
            Some(id)
        });
        match new.flatten() {
            Some(id) => self.pick = Pick::Part(id),
            None => self.error("This device does not fit into the patch"),
        }
    }

    fn remove_picked(&mut self) {
        match (self.pick, self.open_patch().map(|p| p.0)) {
            (Pick::Part(id), Some(owner)) => {
                self.capture_plugin(owner.with_part(id));
                self.edit("Remove from the patch", |p| p.remove_part(param_owner(owner), id));
            }
            (Pick::Wire(wire), _) => _ = self.change_patch("Remove a wire", false, |p| p.wires.retain(|w| *w != wire)),
            _ => {}
        }
        self.pick = Pick::Nothing;
    }

    pub fn patch_act(&mut self, act: PatchAct) {
        self.focus = Focus::Patch;
        match act {
            PatchAct::Pick(pick) => self.pick = pick,
            PatchAct::Menu(pick, at) => {
                self.pick = pick;
                self.popup = Some((Popup::Patch, at));
            }
            PatchAct::Move(id, at) => {
                self.change_patch("Move in the patch", true, |p| p.part_mut(id).into_iter().for_each(|p| p.at = at));
            }
            PatchAct::Done => self.history.end_gesture(),
            PatchAct::Connect(wire) => {
                let can = self.open_patch().is_some_and(|(_, p)| p.can_connect(wire));
                let is_known = self.open_patch().is_some_and(|(_, p)| p.wires.contains(&wire));
                if can {
                    self.change_patch("Add a wire", false, |p| p.connect(wire));
                } else if wire.from != wire.to && !is_known {
                    self.error("A wire cannot lead back to where it came from");
                }
            }
            PatchAct::Cut(wire) => {
                self.change_patch("Remove a wire", false, |p| p.wires.retain(|w| *w != wire));
            }
            PatchAct::Add(choice, plays) => {
                self.popup = None;
                self.add_part(&choice, plays);
            }
            PatchAct::Copy => {
                let Pick::Part(id) = self.pick else { return };
                if let Some((owner, _)) = self.open_patch() {
                    self.capture_plugin(owner.with_part(id));
                }
                let new = self.change_patch("Copy in the patch", false, |p| p.copy(id)).flatten();
                self.pick = new.map_or(self.pick, Pick::Part);
            }
            PatchAct::Loosen => {
                if let Pick::Part(id) = self.pick {
                    self.change_patch("Remove wires", false, |p| p.wires.retain(|w| w.from != id && w.to != id));
                }
            }
            PatchAct::Remove => self.remove_picked(),
            PatchAct::Tidy => _ = self.change_patch("Arrange the patch", false, Patch::tidy),
        }
    }

    pub fn board(&self, patch: &Patch, color: Color) -> Board {
        let c = colors();
        let mut boxes = Vec::new();
        let end = |id: u32, name: &str, x: f32| Box_ {
            id,
            at: Point::new(x, 20.0),
            size: Size::new(END, TALL),
            name: name.into(),
            detail: String::new(),
            color,
            takes: id == PATCH_OUT,
            has_key: false,
            gives: id == PATCH_IN,
            is_on: true,
        };
        if !patch.plays {
            boxes.push(end(PATCH_IN, "In", 14.0));
        }
        let far = patch.parts.iter().map(|p| p.at.0 + WIDE + 50.0).fold(420.0, f32::max);
        boxes.push(end(PATCH_OUT, "Out", far));
        boxes.extend(patch.parts.iter().map(|part| {
            let kind = match &part.device {
                Device::BuiltIn { kind, .. } => zeststepper_dsp::device(kind),
                _ => None,
            };
            let is_plugin = matches!(part.device, Device::Plugin(_));
            let mut name = part_title(part);
            if name.chars().count() > 17 {
                name = name.chars().take(16).chain(['…']).collect();
            }
            Box_ {
                id: part.id,
                at: Point::new(part.at.0, part.at.1),
                size: Size::new(WIDE, TALL),
                name,
                detail: detail(part),
                color: if is_plugin { c.midi } else if part.plays { color } else { c.soft },
                takes: !part.plays,
                has_key: !part.plays && (is_plugin || kind.is_some_and(|k| k.has_key_input)),
                gives: true,
                is_on: part.mix.on,
            }
        }));
        Board { boxes, wires: patch.wires.clone(), pick: self.pick, color }
    }

    pub fn patch_view(&self, owner: PluginOwner, patch: &Patch, color: Color) -> Element<'_, Message> {
        let c = colors();
        let board = canvas::Canvas::new(self.board(patch, color));
        let menu = |name: &'static str, plays| menu_button(chip("plus", name), "", move |at| Message::OpenPopup(Popup::AddPart(plays), at));
        let hint = match self.pick {
            _ if patch.parts.is_empty() => "Add a device to start",
            Pick::Wire(_) => "A new effect goes into the chosen wire",
            _ => "Drag from a dot to connect, click a device to change it",
        };
        let mut tools = row![].spacing(6).align_y(Alignment::Center);
        if patch.plays {
            tools = tools.push(menu("Add instrument", true));
        }
        let tools = tools
            .push(menu("Add effect", false))
            .push(patch.pads.then(|| text_button("Pads", Look::Raised, Some(Message::Pads(PadAct::Page(true))))))
            .push(text_button("Arrange", Look::Raised, Some(Message::Patch(PatchAct::Tidy))))
            .push(space::horizontal())
            .push(label(hint, SMALL, c.muted));
        let board = board.width(Length::Fill).height(Length::Fill);
        let content = column![tools].spacing(8).padding(iced::Padding { bottom: 10.0, ..Default::default() });
        if let Pick::Part(id) = self.pick
            && let Some(part) = patch.part(id)
        {
            let settings = self.part_settings(owner, part, color);
            let both = row![container(board).width(Length::FillPortion(3)), container(settings).width(Length::FillPortion(2))];
            return content.push(both.spacing(14)).into();
        }
        content.push(board).into()
    }

    pub fn part_settings(&self, owner: PluginOwner, part: &Part, color: Color) -> Element<'_, Message> {
        let c = colors();
        let spot = owner.with_part(part.id);
        let names: &[usize] = if part.plays { &[0, 1, 2, 4, 5, 6, 7, 8, 9] } else { &[0, 3, 1, 2] };
        let cells = names.iter().filter_map(|i| {
            let target = target_in(spot, PART[*i].id);
            Some(param_cell(target.clone(), self.shown(&target)?, color))
        });
        let mut head = row![label(part_title(part), 15.0, c.text), space::horizontal()].spacing(8).align_y(Alignment::Center);
        if !matches!(part.device, Device::Patch(_)) {
            head = head.push(menu_button(chip("song", "Presets"), "", move |at| Message::OpenPopup(Popup::Presets(spot), at)));
        }
        head = head
            .push(icon_button("copy", "Copy", Look::Plain, Some(Message::Patch(PatchAct::Copy))))
            .push(icon_button("trash", "Remove from the patch", Look::Plain, Some(Message::Patch(PatchAct::Remove))));
        let mix = row(cells).spacing(2).wrap().vertical_spacing(12);
        let mix = container(mix).padding([10, 6]).width(Length::Fill).style(move |_| container::Style {
            background: Some(c.inset.into()),
            border: border(c.line_soft, 6.0),
            ..Default::default()
        });
        let settings = column![mix, self.device_body(spot, &part.device, color)].spacing(14);
        let settings = container(settings).padding(iced::Padding { right: 14.0, ..Default::default() });
        column![head, scrollable(settings).height(Length::Fill).style(theme::scroll)].spacing(8).into()
    }
}

fn free_place(patch: &Patch, pick: Pick, plays: bool) -> (f32, f32) {
    let place = |id: u32| patch.part(id).map(|p| p.at);
    let mut at = match pick {
        _ if plays => DEFAULT_PART,
        Pick::Part(id) => place(id).map_or(DEFAULT_PART, |at| (at.0 + WIDE + 46.0, at.1)),
        Pick::Wire(wire) => place(wire.from).map_or((DEFAULT_PART.0 + 40.0, DEFAULT_PART.1), |at| (at.0 + WIDE + 46.0, at.1)),
        Pick::Nothing => {
            let x = patch.parts.iter().map(|p| p.at.0 + WIDE + 46.0).fold(DEFAULT_PART.0 + 40.0, f32::max);
            (x, DEFAULT_PART.1)
        }
    };
    let taken = |at: (f32, f32)| patch.parts.iter().any(|p| (p.at.0 - at.0).abs() < WIDE + 10.0 && (p.at.1 - at.1).abs() < TALL + 10.0);
    while taken(at) {
        at.1 += TALL + 18.0;
    }
    at
}
