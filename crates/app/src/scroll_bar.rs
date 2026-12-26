use iced::widget::canvas::{self, Frame, Geometry};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, mouse};

use crate::kit::{rounded, scroll_lines};
use crate::message::Message;
use crate::theme::colors;

pub const HEIGHT: f32 = 14.0;
const SHORTEST: f32 = 28.0;

#[derive(Debug, Clone, Copy)]
pub struct ScrollBar {
    pub from: f64,
    pub per_pixel: f64,
    pub whole: f64,
    pub room: f64,
    pub inset: f32,
    pub to: fn(f64) -> Message,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Grab {
    x: f32,
    from: f64,
    whole: f64,
}

#[derive(Debug, Default)]
pub struct ScrollState {
    grab: Option<Grab>,
}

impl ScrollBar {
    fn shown(&self, width: f32) -> f64 {
        (width - self.inset).max(1.0) as f64 * self.per_pixel
    }

    fn whole(&self, width: f32, grab: Option<Grab>) -> f64 {
        let shown = self.shown(width);
        grab.map_or((self.whole + shown * self.room).max(self.from + shown), |g| g.whole)
    }

    pub fn thumb(&self, width: f32, state: &ScrollState) -> (f32, f32) {
        let whole = self.whole(width, state.grab);
        let track = (width - self.inset).max(1.0);
        let long = ((self.shown(width) / whole) as f32 * track).max(SHORTEST).min(track);
        let last = (whole - self.shown(width)).max(1e-9);
        let place = (self.from / last).clamp(0.0, 1.0) as f32;
        (self.inset + place * (track - long), long)
    }

    fn moved(&self, width: f32, state: &ScrollState, x: f32) -> Option<Message> {
        let grab = state.grab?;
        let (_, long) = self.thumb(width, state);
        let way = width - self.inset - long;
        let last = (grab.whole - self.shown(width)).max(0.0);
        (way > 0.0).then(|| (self.to)((grab.from + (x - grab.x) as f64 / way as f64 * last).clamp(0.0, last)))
    }

    pub fn view<'a>(self) -> Element<'a, Message> {
        canvas::Canvas::new(self).width(Length::Fill).height(HEIGHT).into()
    }
}

impl canvas::Program<Message> for ScrollBar {
    type State = ScrollState;

    fn update(&self, state: &mut ScrollState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<Message>> {
        let send = |message: Message| canvas::Action::publish(message).and_capture();
        let width = bounds.width;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(bounds).filter(|at| at.x >= self.inset)?;
                let (start, long) = self.thumb(width, state);
                let whole = self.whole(width, None);
                if (start..start + long).contains(&at.x) {
                    state.grab = Some(Grab { x: at.x, from: self.from, whole });
                    return Some(canvas::Action::capture());
                }
                state.grab = Some(Grab { x: start + long / 2.0, from: self.from, whole });
                self.moved(width, state, at.x).map(send)
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => self.moved(width, state, position.x - bounds.x).map(send),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.grab.take().map(|_| canvas::Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                cursor.position_in(bounds)?;
                let (x, y) = scroll_lines(delta);
                let by = (if x == 0.0 { y } else { x }) as f64 * -60.0 * self.per_pixel;
                let last = (self.whole(width, None) - self.shown(width)).max(0.0);
                Some(send((self.to)((self.from + by).clamp(0.0, last))))
            }
            _ => None,
        }
    }

    fn draw(&self, state: &ScrollState, renderer: &Renderer, _: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let mut frame = Frame::new(renderer, bounds.size());
        let track = Size::new((bounds.width - self.inset).max(0.0), HEIGHT - 6.0);
        rounded(&mut frame, Point::new(self.inset, 3.0), track, 4.0, c.inset);
        let (start, long) = self.thumb(bounds.width, state);
        let is_all = long >= track.width - 1.0;
        let color = if is_all { c.line } else if state.grab.is_some() || cursor.is_over(bounds) { c.soft } else { c.muted };
        rounded(&mut frame, Point::new(start, 3.0), Size::new(long, HEIGHT - 6.0), 4.0, color);
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, state: &ScrollState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.grab.is_some() {
            return mouse::Interaction::Grabbing;
        }
        if cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::canvas::Program;
    use iced::{Vector, mouse::Cursor};

    use super::*;
    use crate::message::SongAct;

    const BOUNDS: Rectangle = Rectangle { x: 20.0, y: 300.0, width: 1100.0, height: HEIGHT };

    fn bar(from: f64) -> ScrollBar {
        ScrollBar { from, per_pixel: 1.0, whole: 4000.0, room: 0.0, inset: 100.0, to: |from| Message::Song(SongAct::ScrollTo(from)) }
    }

    fn send(bar: &ScrollBar, state: &mut ScrollState, x: f32, event: fn(Point) -> mouse::Event) -> Option<f64> {
        let at = Point::new(x, 5.0) + Vector::new(BOUNDS.x, BOUNDS.y);
        let action = bar.update(state, &Event::Mouse(event(at)), BOUNDS, Cursor::Available(at))?;
        match action.into_inner().0 {
            Some(Message::Song(SongAct::ScrollTo(to))) => Some(to),
            _ => None,
        }
    }

    #[test]
    fn the_thumb_shows_which_part_is_seen() {
        let state = ScrollState::default();
        assert_eq!(bar(0.0).thumb(1100.0, &state), (100.0, 250.0));
        assert_eq!(bar(3000.0).thumb(1100.0, &state), (850.0, 250.0));
        assert_eq!(bar(7000.0).thumb(1100.0, &state).0 + bar(7000.0).thumb(1100.0, &state).1, 1100.0);
        assert_eq!(ScrollBar { whole: 500.0, ..bar(0.0) }.thumb(1100.0, &state), (100.0, 1000.0));
        assert_eq!(ScrollBar { whole: 1e9, ..bar(0.0) }.thumb(1100.0, &state).1, SHORTEST);
    }

    #[test]
    fn the_thumb_is_dragged_and_a_click_jumps() {
        let mut state = ScrollState::default();
        let press = |_| mouse::Event::ButtonPressed(mouse::Button::Left);
        let release = |_| mouse::Event::ButtonReleased(mouse::Button::Left);
        let moved = |position| mouse::Event::CursorMoved { position };
        assert_eq!(send(&bar(0.0), &mut state, 150.0, moved), None);
        assert_eq!(send(&bar(0.0), &mut state, 150.0, press), None);
        assert_eq!(send(&bar(0.0), &mut state, 525.0, moved), Some(1500.0));
        assert_eq!(send(&bar(1500.0), &mut state, 5000.0, moved), Some(3000.0));
        assert_eq!(send(&bar(3000.0), &mut state, -900.0, moved), Some(0.0));
        send(&bar(0.0), &mut state, 0.0, release);
        assert_eq!(send(&bar(0.0), &mut state, 400.0, moved), None);
        assert_eq!(send(&bar(0.0), &mut state, 600.0, press), Some(1500.0));
        send(&bar(0.0), &mut state, 0.0, release);
        assert_eq!(send(&bar(0.0), &mut state, 50.0, press), None);
        let wheel = |_| mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Lines { x: 0.0, y: -2.0 } };
        assert_eq!(send(&bar(1000.0), &mut state, 300.0, wheel), Some(1120.0));
    }
}
