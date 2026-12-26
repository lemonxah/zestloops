use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse as core_mouse, overlay, renderer, text};
use iced::{
    Element, Event, Length, Pixels, Point, Rectangle, Renderer, Size, Task, Theme, Vector, alignment, mouse, touch, window,
};
use zeststepper_audio::sample_file;
use zeststepper_model::{ChannelId, ClipSource, TrackId};

use crate::app::App;
use crate::kit::TEXT;
use crate::message::{DeviceChoice, Message, PatchAct};
use crate::theme::{border, colors, fade};

const FAR: f32 = 6.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(350);
const ARRIVES: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq)]
pub enum Load {
    Sound(PathBuf),
    Device(DeviceChoice, bool),
    Clip(ClipSource),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    Song,
    Rack,
    Channel(ChannelId),
    Track(TrackId),
    Device,
    Pad(u8),
}

#[derive(Debug, Clone)]
pub enum DragAct {
    Start(Load, String),
    Drop(Spot, Point),
    End { outside: bool },
}

impl App {
    pub fn drag_act(&mut self, act: DragAct) -> Task<Message> {
        match act {
            DragAct::Start(load, name) => {
                self.popup = None;
                self.dragged = Some((load, name));
            }
            DragAct::End { outside } => {
                self.dropped = self.dragged.take();
                self.arriving = outside.then(Instant::now);
            }
            DragAct::Drop(place, at) => {
                self.arriving = None;
                let load = self.dropped.take().or(self.dragged.take());
                if let Some((load, _)) = load.filter(|l| self.takes(place, &l.0)) {
                    return self.drop_on(place, at, load);
                }
            }
        }
        Task::none()
    }

    fn takes(&self, place: Spot, load: &Load) -> bool {
        match (place, load) {
            (Spot::Song, Load::Sound(path)) => !sample_file::is_font(path),
            (Spot::Song, Load::Clip(_)) => true,
            (Spot::Rack | Spot::Channel(_), Load::Sound(_) | Load::Device(_, true)) => true,
            (Spot::Channel(_), Load::Device(_, false)) => true,
            (Spot::Track(_), Load::Device(_, false)) => true,
            (Spot::Device | Spot::Pad(_), Load::Sound(_)) => true,
            (Spot::Device, Load::Device(choice, plays)) => match self.open_patch() {
                Some((_, patch)) => (patch.plays || !plays) && !matches!(choice, DeviceChoice::Patch(_) | DeviceChoice::Pads),
                None => true,
            },
            _ => false,
        }
    }

    fn drop_on(&mut self, place: Spot, at: Point, load: Load) -> Task<Message> {
        match (place, load) {
            (Spot::Song, load) => return self.drop_on_song(at, load),
            (Spot::Rack, Load::Sound(path)) => return self.add_sample_channel(path),
            (Spot::Channel(id), Load::Sound(path)) => return self.put_sound_in(id, path),
            (Spot::Device, Load::Sound(path)) => return self.replace_sample(path),
            (Spot::Pad(key), Load::Sound(path)) => return self.drop_on_pad(key, path),
            (Spot::Rack, Load::Device(choice, true)) => self.set_instrument(None, &choice),
            (Spot::Channel(id), Load::Device(choice, true)) => self.set_instrument(Some(id), &choice),
            (Spot::Channel(id), Load::Device(choice, false)) => self.add_channel_effect(id, &choice),
            (Spot::Track(id), Load::Device(choice, false)) => self.add_effect(id, &choice),
            (Spot::Device, Load::Device(choice, plays)) => match (self.open_patch().is_some(), plays) {
                (true, _) => self.patch_act(PatchAct::Add(choice, plays)),
                (false, true) => self.set_instrument(self.channel, &choice),
                (false, false) => self.add_effect(self.track, &choice),
            },
            _ => {}
        }
        Task::none()
    }

    pub fn drop_zone<'a>(&self, place: Spot, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        let is_arriving = self.arriving.is_some_and(|at| at.elapsed() < ARRIVES);
        let load = if is_arriving { self.dropped.as_ref() } else { self.dragged.as_ref() };
        let state = match load.is_some_and(|l| self.takes(place, &l.0)) {
            false => Waits::No,
            true if is_arriving => Waits::Now,
            true => Waits::ForRelease,
        };
        Element::new(Handle { content: content.into(), role: Role::Zone(place, state) })
    }
}

enum Role {
    Grab { load: Load, name: String, twice: Option<Message> },
    Zone(Spot, Waits),
}

#[derive(Clone, Copy, PartialEq)]
enum Waits {
    No,
    ForRelease,
    Now,
}

struct Handle<'a> {
    content: Element<'a, Message>,
    role: Role,
}

#[derive(Default)]
struct HandleState {
    from: Option<Point>,
    last: Option<(Instant, Point)>,
}

pub fn grab<'a>(content: impl Into<Element<'a, Message>>, load: Load, name: String, twice: Option<Message>) -> Element<'a, Message> {
    Element::new(Handle { content: content.into(), role: Role::Grab { load, name, twice } })
}

impl Handle<'_> {
    fn follow(&self, state: &mut HandleState, event: &Event, layout: Layout<'_>, cursor: core_mouse::Cursor, shell: &mut Shell<'_, Message>) {
        match (&self.role, event) {
            (Role::Grab { twice, .. }, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) | Event::Touch(touch::Event::FingerPressed { .. })) => {
                let Some(at) = cursor.position_over(layout.bounds()) else { return };
                let now = Instant::now();
                let is_second = state.last.is_some_and(|(when, place)| now - when < DOUBLE_CLICK && place.distance(at) < FAR);
                state.from = Some(at);
                state.last = (!is_second).then_some((now, at));
                if let (true, Some(message)) = (is_second, twice) {
                    shell.publish(message.clone());
                    state.from = None;
                }
            }
            (Role::Grab { load, name, .. }, Event::Mouse(mouse::Event::CursorMoved { position }) | Event::Touch(touch::Event::FingerMoved { position, .. })) => {
                if state.from.is_some_and(|from| from.distance(*position) > FAR) {
                    state.from = None;
                    shell.publish(Message::Drag(DragAct::Start(load.clone(), name.clone())));
                }
            }
            (Role::Grab { .. }, Event::Mouse(mouse::Event::ButtonReleased(_)) | Event::Touch(touch::Event::FingerLifted { .. })) => state.from = None,
            (Role::Zone(place, Waits::Now), _) => {
                if let Some(at) = cursor.position_in(layout.bounds()) {
                    shell.publish(Message::Drag(DragAct::Drop(*place, at)));
                }
            }
            (Role::Zone(place, Waits::ForRelease), Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) | Event::Touch(touch::Event::FingerLifted { .. })) => {
                if let Some(at) = cursor.position_in(layout.bounds()) {
                    shell.publish(Message::Drag(DragAct::Drop(*place, at)));
                }
            }
            _ => {}
        }
    }
}

impl Widget<Message, Theme, Renderer> for Handle<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<HandleState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(HandleState::default())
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
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        self.follow(tree.state.downcast_mut(), event, layout, cursor, shell);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: core_mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if matches!(self.role, Role::Zone(_, Waits::ForRelease)) && cursor.is_over(layout.bounds()) {
            return mouse::Interaction::Copy;
        }
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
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
        let shown = layout.bounds().intersection(viewport);
        if let (Role::Zone(_, Waits::ForRelease), Some(bounds)) = (&self.role, shown) {
            let c = colors();
            let is_over = cursor.is_over(layout.bounds());
            let quad = renderer::Quad { bounds, border: border(if is_over { c.accent } else { fade(c.accent, 0.35) }, 6.0), ..renderer::Quad::default() };
            renderer.with_layer(bounds, |r| r.fill_quad(quad, fade(c.accent, if is_over { 0.1 } else { 0.0 })));
        }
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

pub struct Carried(pub String);

impl Widget<Message, Theme, Renderer> for Carried {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        _: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: core_mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => shell.request_redraw(),
            Event::Mouse(mouse::Event::ButtonReleased(_)) | Event::Touch(touch::Event::FingerLifted { .. }) => {
                let outside = !cursor.is_over(layout.bounds());
                shell.publish(Message::Drag(DragAct::End { outside }));
            }
            Event::Window(window::Event::Unfocused) => shell.publish(Message::Drag(DragAct::End { outside: false })),
            _ => {}
        }
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: core_mouse::Cursor,
        _: &Rectangle,
    ) {
        let Some(at) = cursor.land().position() else { return };
        let c = colors();
        let width = (self.0.chars().count() as f32 * 7.2 + 22.0).clamp(60.0, 320.0);
        let x = (at.x + 14.0).min(layout.bounds().width - width);
        let bounds = Rectangle::new(Point::new(x, at.y + 12.0), Size::new(width, 26.0));
        renderer.with_layer(layout.bounds(), |renderer| {
            renderer.fill_quad(renderer::Quad { bounds, border: border(c.accent, 6.0), ..renderer::Quad::default() }, c.raised);
            let words = text::Text {
                content: self.0.clone(),
                bounds: Size::new(width - 18.0, 26.0),
                size: Pixels(TEXT),
                line_height: text::LineHeight::default(),
                font: iced::Font::DEFAULT,
                align_x: text::Alignment::Left,
                align_y: alignment::Vertical::Center,
                shaping: text::Shaping::Advanced,
                wrapping: text::Wrapping::None,
            };
            text::Renderer::fill_text(renderer, words, Point::new(bounds.x + 10.0, bounds.center_y()), c.text, bounds);
        });
    }
}
