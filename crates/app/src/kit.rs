use std::time::{Duration, Instant};

use iced::advanced;
use iced::advanced::graphics::text::Paragraph;
use iced::advanced::text::Paragraph as _;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse as core_mouse, overlay, renderer};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke, path::Arc};
use iced::widget::{button, container, pick_list, row, scrollable, text, tooltip};
use iced::{
    Alignment, Color, Element, Event, Length, Pixels, Point, Radians, Rectangle, Renderer, Size, Theme, Vector,
    alignment, keyboard, mouse, touch,
};
use zestloops_model::ParamTarget;

use crate::icons::icon;
use crate::message::Message;
use crate::params::Param;
use crate::theme::{self, Look, colors, fade, mix};

pub const TEXT: f32 = 13.0;
pub const SMALL: f32 = 11.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(350);

#[derive(Debug, Clone, Default)]
pub struct Presses(Option<(Instant, Point)>);

impl Presses {
    pub fn is_double(&mut self, at: Point) -> bool {
        let now = Instant::now();
        let again = self.0.take().is_some_and(|(last, place)| now - last < DOUBLE_CLICK && place.distance(at) < 4.0);
        if !again {
            self.0 = Some((now, at));
        }
        again
    }
}

pub fn label<'a>(content: impl text::IntoFragment<'a>, size: f32, color: Color) -> text::Text<'a> {
    text(content).size(size).color(color)
}

pub fn text_width(content: &str, size: f32) -> f32 {
    let bounds = Size::new(f32::INFINITY, f32::INFINITY);
    Paragraph::with_text(advanced::Text {
        content,
        bounds,
        size: size.into(),
        line_height: advanced::text::LineHeight::default(),
        font: iced::Font::DEFAULT,
        align_x: advanced::text::Alignment::Default,
        align_y: alignment::Vertical::Top,
        shaping: advanced::text::Shaping::default(),
        wrapping: advanced::text::Wrapping::None,
    })
    .min_width()
}

pub fn sideways<'a>(list: scrollable::Scrollable<'a, Message>) -> Element<'a, Message> {
    PressAt { is_turned: true, ..press_at(list) }.into()
}

fn turned(event: &Event) -> Option<Event> {
    let Event::Mouse(mouse::Event::WheelScrolled { delta }) = event else { return None };
    let delta = match *delta {
        mouse::ScrollDelta::Lines { x: 0.0, y } => mouse::ScrollDelta::Lines { x: y, y },
        mouse::ScrollDelta::Pixels { x: 0.0, y } => mouse::ScrollDelta::Pixels { x: y, y },
        _ => return None,
    };
    Some(Event::Mouse(mouse::Event::WheelScrolled { delta }))
}

pub fn dot<'a>(color: Color) -> Element<'a, Message> {
    let style = move |_: &Theme| container::Style { background: Some(color.into()), border: iced::border::rounded(4), ..container::Style::default() };
    container(iced::widget::space::horizontal().width(8)).width(8).height(8).style(style).into()
}

pub fn tip<'a>(content: impl Into<Element<'a, Message>>, hint: impl Into<String>) -> Element<'a, Message> {
    let hint: String = hint.into();
    if hint.is_empty() {
        return content.into();
    }
    let body = container(label(hint, SMALL, colors().text)).padding([4, 8]).style(theme::popup);
    tooltip(content, body, tooltip::Position::Bottom).gap(4).delay(Duration::from_millis(500)).into()
}

pub fn icon_button<'a>(name: &str, hint: &str, look: Look, message: Option<Message>) -> Element<'a, Message> {
    let c = colors();
    let color = match (look, message.is_some()) {
        (_, false) => c.faint,
        (Look::On, _) => c.accent,
        (Look::Accent, _) => c.on_accent,
        (Look::Danger, _) => c.danger,
        _ => c.soft,
    };
    let content = container(icon(name, 16.0, color)).center(Length::Fill);
    tip(
        button(content).width(28).height(28).padding(0).style(theme::button_style(look)).on_press_maybe(message),
        hint,
    )
}

pub fn small_icon<'a>(name: &str, hint: &str, look: Look, message: Option<Message>) -> Element<'a, Message> {
    let c = colors();
    let color = if look == Look::On { c.accent } else { c.muted };
    let content = container(icon(name, 12.0, color)).center(Length::Fill);
    tip(
        button(content).width(20).height(20).padding(0).style(theme::button_style(look)).on_press_maybe(message),
        hint,
    )
}

pub fn text_button<'a>(content: impl text::IntoFragment<'a>, look: Look, message: Option<Message>) -> Element<'a, Message> {
    button(text(content).size(TEXT)).padding([5, 12]).style(theme::button_style(look)).on_press_maybe(message).into()
}

pub fn letter<'a>(content: &'a str, hint: &str, on: bool, color: Color, message: Message) -> Element<'a, Message> {
    let c = colors();
    let style = move |_: &Theme, status: button::Status| {
        let hovered = status == button::Status::Hovered;
        button::Style {
            background: Some((if on { color } else if hovered { c.hover } else { c.raised }).into()),
            text_color: if on { theme::readable_on(color) } else { c.muted },
            border: theme::border(if on { color } else { c.line }, 4.0),
            ..button::Style::default()
        }
    };
    let body = container(text(content).size(SMALL)).center(Length::Fill);
    tip(button(body).width(if content.len() > 2 { 30 } else { 20 }).height(20).padding(0).style(style).on_press(message), hint)
}

pub fn choose<'a, T: Clone + PartialEq + ToString + 'a>(
    options: impl Into<Vec<T>>,
    selected: Option<T>,
    width: impl Into<Length>,
    choose: impl Fn(T) -> Message + 'a,
) -> Element<'a, Message> {
    pick_list(options.into(), selected, choose)
        .text_size(TEXT)
        .padding([4, 8])
        .width(width)
        .style(theme::pick)
        .menu_style(theme::pick_menu)
        .into()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Knob,
    Fader,
    Number,
    Bar,
}

pub struct Control {
    pub target: ParamTarget,
    pub param: Param,
    pub shape: Shape,
    pub color: Color,
}

#[derive(Default)]
pub struct Drag {
    from: Option<(f32, f32)>,
    presses: Presses,
    fine: bool,
}

impl Control {
    fn travel(&self, bounds: Rectangle) -> f32 {
        match self.shape {
            Shape::Fader => (bounds.height - FADER_CAP).max(20.0),
            Shape::Bar => bounds.width,
            Shape::Number => 400.0,
            Shape::Knob => 160.0,
        }
    }

    fn at_cursor(&self, from: (f32, f32), position: Point, travel: f32, fine: bool) -> f32 {
        let moved = if self.shape == Shape::Bar { position.x - from.0 } else { from.0 - position.y };
        let speed = if fine { 0.1 } else { 1.0 };
        self.param.spec.from_unit(from.1 + moved / travel * speed)
    }
}

impl canvas::Program<Message> for Control {
    type State = Drag;

    fn update(
        &self,
        state: &mut Drag,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let send = |value: f32| canvas::Action::publish(Message::Param(self.target.clone(), value)).and_capture();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.fine = modifiers.shift();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if cursor.is_over(bounds) => {
                let position = cursor.position()?;
                if state.presses.is_double(position) {
                    if self.shape == Shape::Number {
                        return Some(canvas::Action::publish(Message::TypeValue(self.target.clone())).and_capture());
                    }
                    let value = self.param.spec.default;
                    return Some(canvas::Action::publish(Message::ParamOnce(self.target.clone(), value)).and_capture());
                }
                let start = if self.shape == Shape::Bar { position.x } else { position.y };
                state.from = Some((start, self.param.spec.to_unit(self.param.value)));
                Some(canvas::Action::publish(Message::Hint(self.target.clone())).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if cursor.is_over(bounds) => {
                let menu = Message::ParamMenu(self.target.clone(), cursor.position()?);
                Some(canvas::Action::publish(menu).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let from = state.from?;
                Some(send(self.at_cursor(from, *position, self.travel(bounds), state.fine)))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.from.take().is_some() => {
                Some(canvas::Action::publish(Message::ParamDone).and_capture())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
                let lines = scroll_lines(delta).1;
                let spec = &self.param.spec;
                let coarse = matches!(spec.scale, zestloops_dsp::Scale::Integer | zestloops_dsp::Scale::Choice(_));
                let value = if coarse {
                    spec.clamp(self.param.value + lines.signum())
                } else if self.shape == Shape::Number {
                    spec.clamp(self.param.value + lines * if state.fine { 0.1 } else { 1.0 })
                } else {
                    spec.from_unit(spec.to_unit(self.param.value) + lines * if state.fine { 0.004 } else { 0.02 })
                };
                Some(send(value))
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &Drag,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let hot = state.from.is_some() || cursor.is_over(bounds);
        let unit = self.param.spec.to_unit(self.param.value);
        match self.shape {
            Shape::Knob => draw_knob(&mut frame, unit, self.param.spec.min < 0.0, self.color, hot),
            Shape::Fader => draw_fader(&mut frame, unit, self.param.spec.to_unit(1.0), self.color, hot),
            Shape::Bar => draw_bar(&mut frame, unit, self.param.spec.min < 0.0, self.color, hot),
            Shape::Number => {
                let c = colors();
                let text = format!("{:.2}", self.param.value);
                let center = frame.center();
                draw_text(&mut frame, text, center, 16.0, if hot { c.accent } else { c.text }, Place::Center);
            }
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Drag, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let sideways = self.shape == Shape::Bar;
        match (state.from.is_some(), cursor.is_over(bounds)) {
            (true, _) => mouse::Interaction::Grabbing,
            (_, true) if sideways => mouse::Interaction::ResizingHorizontally,
            (_, true) => mouse::Interaction::ResizingVertically,
            _ => mouse::Interaction::default(),
        }
    }
}

pub struct Dial {
    pub unit: f32,
    pub color: Color,
    pub to: Box<dyn Fn(f32) -> Message>,
    pub done: Message,
}

#[derive(Default)]
pub struct DialState {
    from: Option<(f32, f32)>,
    fine: bool,
}

impl canvas::Program<Message> for Dial {
    type State = DialState;

    fn update(&self, state: &mut DialState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<Message>> {
        let send = |unit: f32| canvas::Action::publish((self.to)(unit.clamp(0.0, 1.0))).and_capture();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.fine = modifiers.shift();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if cursor.is_over(bounds) => {
                state.from = Some((cursor.position()?.y, self.unit));
                Some(canvas::Action::capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let (y, unit) = state.from?;
                Some(send(unit + (y - position.y) / if state.fine { 1600.0 } else { 160.0 }))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.from.take().is_some() => {
                Some(canvas::Action::publish(self.done.clone()).and_capture())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
                Some(send(self.unit + scroll_lines(delta).1 * if state.fine { 0.004 } else { 0.02 }))
            }
            _ => None,
        }
    }

    fn draw(&self, state: &DialState, renderer: &Renderer, _: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        draw_knob(&mut frame, self.unit, false, self.color, state.from.is_some() || cursor.is_over(bounds));
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, state: &DialState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        match (state.from.is_some(), cursor.is_over(bounds)) {
            (true, _) => mouse::Interaction::Grabbing,
            (_, true) => mouse::Interaction::ResizingVertically,
            _ => mouse::Interaction::default(),
        }
    }
}

pub fn scroll_lines(delta: &mouse::ScrollDelta) -> (f32, f32) {
    match delta {
        mouse::ScrollDelta::Lines { x, y } => (*x, *y),
        mouse::ScrollDelta::Pixels { x, y } => (x / 40.0, y / 40.0),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Left,
    Center,
    Right,
}

pub fn draw_text(frame: &mut Frame, content: impl Into<String>, at: Point, size: f32, color: Color, place: Place) {
    frame.fill_text(canvas::Text {
        content: content.into(),
        position: at,
        color,
        size: Pixels(size),
        align_x: match place {
            Place::Left => text::Alignment::Left,
            Place::Center => text::Alignment::Center,
            Place::Right => text::Alignment::Right,
        },
        align_y: alignment::Vertical::Center,
        ..canvas::Text::default()
    });
}

pub fn line(frame: &mut Frame, from: Point, to: Point, color: Color, width: f32) {
    frame.stroke(&Path::line(from, to), Stroke::default().with_color(color).with_width(width));
}

pub fn rounded(frame: &mut Frame, at: Point, size: Size, radius: f32, color: Color) {
    if size.width > 0.0 && size.height > 0.0 {
        let radius = radius.min(size.width / 2.0).min(size.height / 2.0);
        frame.fill(&Path::rounded_rectangle(at, size, radius.into()), color);
    }
}

fn arc(center: Point, radius: f32, from: f32, to: f32) -> Path {
    let turn = |unit: f32| Radians((135.0 + 270.0 * unit).to_radians());
    Path::new(|b| {
        b.arc(Arc { center, radius, start_angle: turn(from), end_angle: turn(to) });
    })
}

fn draw_knob(frame: &mut Frame, unit: f32, two_sided: bool, color: Color, hot: bool) {
    let c = colors();
    let center = frame.center();
    let radius = frame.width().min(frame.height()) / 2.0 - 2.0;
    let round = |color: Color, width: f32| Stroke {
        line_cap: canvas::LineCap::Round,
        ..Stroke::default().with_color(color).with_width(width)
    };
    let width = (radius * 0.2).max(2.0);
    frame.fill(&Path::circle(center, radius - width), if hot { c.hover } else { c.raised });
    frame.stroke(&arc(center, radius - width / 2.0, 0.0, 1.0), round(c.line, width));
    let from: f32 = if two_sided { 0.5 } else { 0.0 };
    if (unit - from).abs() > 0.002 {
        frame.stroke(&arc(center, radius - width / 2.0, from.min(unit), from.max(unit)), round(color, width));
    }
    let angle = (135.0 + 270.0 * unit).to_radians();
    let at = |distance: f32| center + Vector::new(angle.cos() * distance, angle.sin() * distance);
    frame.stroke(&Path::line(at(radius * 0.25), at(radius * 0.62)), round(c.text, 2.0));
}

const FADER_CAP: f32 = 22.0;

fn draw_fader(frame: &mut Frame, unit: f32, unity: f32, color: Color, hot: bool) {
    let c = colors();
    let (width, height) = (frame.width(), frame.height());
    let travel = height - FADER_CAP;
    let y = |unit: f32| FADER_CAP / 2.0 + travel * (1.0 - unit);
    rounded(frame, Point::new(width / 2.0 - 2.0, FADER_CAP / 2.0), Size::new(4.0, travel), 2.0, c.inset);
    line(frame, Point::new(3.0, y(unity)), Point::new(width - 3.0, y(unity)), c.line, 1.0);
    let top = Point::new(width / 2.0 - 10.0, y(unit) - FADER_CAP / 2.0);
    rounded(frame, top, Size::new(20.0, FADER_CAP), 4.0, if hot { mix(c.raised, c.text, 0.35) } else { mix(c.raised, c.text, 0.2) });
    let middle = Point::new(top.x + 3.0, y(unit) - 1.0);
    frame.fill_rectangle(middle, Size::new(14.0, 2.0), color);
}

fn draw_bar(frame: &mut Frame, unit: f32, two_sided: bool, color: Color, hot: bool) {
    let c = colors();
    let size = frame.size();
    rounded(frame, Point::ORIGIN, size, 3.0, if hot { c.hover } else { c.inset });
    let from: f32 = if two_sided { 0.5 } else { 0.0 };
    let (a, b) = (from.min(unit) * size.width, from.max(unit) * size.width);
    rounded(frame, Point::new(a, 0.0), Size::new(b - a, size.height), 3.0, fade(color, 0.75));
}

pub fn control<'a>(target: ParamTarget, param: Param, shape: Shape, size: Size, color: Color) -> Element<'a, Message> {
    let program = Control { target, param, shape, color };
    canvas::Canvas::new(program).width(size.width).height(size.height).into()
}

pub fn knob<'a>(target: ParamTarget, param: Param, size: f32, color: Color) -> Element<'a, Message> {
    let hint = format!("{}: {}", param.name, param.text());
    tip(control(target, param, Shape::Knob, Size::new(size, size), color), hint)
}

pub fn knob_about<'a>(target: ParamTarget, param: Param, size: f32, color: Color, about: &str) -> Element<'a, Message> {
    let hint = format!("{about}: {}", param.text());
    tip(control(target, param, Shape::Knob, Size::new(size, size), color), hint)
}

pub struct Meter {
    pub level: (f32, f32),
}

pub fn meter_unit(level: f32) -> f32 {
    ((20.0 * level.max(1e-6).log10() + 60.0) / 66.0).clamp(0.0, 1.0)
}

impl canvas::Program<Message> for Meter {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let mut frame = Frame::new(renderer, bounds.size());
        let upright = bounds.height > bounds.width;
        let (long, wide) = if upright { (bounds.height, bounds.width) } else { (bounds.width, bounds.height) };
        let bar = (wide - 2.0) / 2.0;
        for (i, level) in [self.level.0, self.level.1].into_iter().enumerate() {
            let across = i as f32 * (bar + 2.0);
            let mut part = |from: f32, to: f32, color: Color| {
                let (from, to) = (from * long, to * long);
                let (at, size) = if upright {
                    (Point::new(across, long - to), Size::new(bar, to - from))
                } else {
                    (Point::new(from, across), Size::new(to - from, bar))
                };
                frame.fill_rectangle(at, size, color);
            };
            part(0.0, 1.0, c.inset);
            let unit = meter_unit(level);
            let (warm, hot) = (meter_unit(0.5), meter_unit(1.0));
            part(0.0, unit.min(warm), c.accent);
            if unit > warm {
                part(warm, unit.min(hot), c.warm);
            }
            if unit > hot {
                part(hot, unit, c.danger);
            }
        }
        vec![frame.into_geometry()]
    }
}

pub fn meter<'a>(level: (f32, f32), width: impl Into<Length>, height: impl Into<Length>) -> Element<'a, Message> {
    canvas::Canvas::new(Meter { level }).width(width).height(height).into()
}

pub struct Splitter {
    pub height: f32,
}

impl canvas::Program<Message> for Splitter {
    type State = Option<(f32, f32)>;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if cursor.is_over(bounds) => {
                *state = Some((cursor.position()?.y, self.height));
                Some(canvas::Action::capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let (from, height) = (*state)?;
                Some(canvas::Action::publish(Message::DockHeight(height + from - position.y)).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.take().map(|_| canvas::Action::capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &Self::State, renderer: &Renderer, _: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let mut frame = Frame::new(renderer, bounds.size());
        let hot = state.is_some() || cursor.is_over(bounds);
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), if hot { c.accent } else { c.line_soft });
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Self::State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.is_some() || cursor.is_over(bounds) {
            mouse::Interaction::ResizingVertically
        } else {
            mouse::Interaction::default()
        }
    }
}

type At = Box<dyn Fn(Point) -> Message>;

pub struct PressAt<'a> {
    content: Element<'a, Message>,
    left: Option<At>,
    right: Option<At>,
    is_turned: bool,
}

pub fn press_at<'a>(content: impl Into<Element<'a, Message>>) -> PressAt<'a> {
    PressAt { content: content.into(), left: None, right: None, is_turned: false }
}

impl<'a> PressAt<'a> {
    pub fn left(mut self, message: impl Fn(Point) -> Message + 'static) -> Self {
        self.left = Some(Box::new(message));
        self
    }

    pub fn right(mut self, message: impl Fn(Point) -> Message + 'static) -> Self {
        self.right = Some(Box::new(message));
        self
    }
}

impl Widget<Message, Theme, Renderer> for PressAt<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: core_mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let turned = if self.is_turned { turned(event) } else { None };
        let event = turned.as_ref().unwrap_or(event);
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if shell.is_event_captured() || !cursor.is_over(layout.bounds()) {
            return;
        }
        let action = match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => &self.left,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => &self.right,
            _ => return,
        };
        if let (Some(action), Some(position)) = (action, cursor.position()) {
            shell.publish(action(position));
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: core_mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let inner = self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer);
        if inner == mouse::Interaction::default() && self.left.is_some() && cursor.is_over(layout.bounds()) {
            return mouse::Interaction::Pointer;
        }
        inner
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: core_mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

impl<'a> From<PressAt<'a>> for Element<'a, Message> {
    fn from(widget: PressAt<'a>) -> Self {
        Element::new(widget)
    }
}

pub fn menu_button<'a>(content: Element<'a, Message>, hint: &str, open: impl Fn(Point) -> Message + 'static) -> Element<'a, Message> {
    let c = colors();
    let body = container(content).padding([5, 8]).style(move |_| container::Style {
        background: Some(c.raised.into()),
        border: theme::border(c.line, 6.0),
        ..container::Style::default()
    });
    tip(press_at(body).left(open), hint)
}

pub fn chip<'a>(name: &str, content: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    let c = colors();
    row![icon(name, 14.0, c.soft), label(content, TEXT, c.text)].spacing(6).align_y(Alignment::Center).into()
}
