use iced::widget::canvas::{self, Event, Frame, Geometry, Path, Stroke};
use iced::widget::{column, container, row, slider, space};
use iced::{Alignment, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, keyboard, mouse};
use zeststepper_dsp::trim::Change;
use zeststepper_dsp::voice::Tune;
use zeststepper_model::note_tools::{ROOTS, Scale};

use crate::app::App;
use crate::device_view::Named;
use crate::editor::Editor;
use crate::kit::{Place, Presses, SMALL, TEXT, choose, draw_text, icon_button, label, line, rounded, scroll_lines, text_button, tip};
use crate::layer::{Layers, fingerprint};
use crate::message::{EditorAct, Keep, Message, NotesAct, Page};
use crate::notes::{is_black, key_name};
use crate::samples::PEAK_FRAMES;
use crate::theme::{self, Look, colors, fade, mix};

const RULER: f32 = 20.0;
const KEYS: f32 = 44.0;
const HEIGHT: f32 = 330.0;
const DIRECT: f64 = (PEAK_FRAMES * 2) as f64;

struct Wave<'a> {
    editor: &'a Editor,
    color: Color,
}

#[derive(Debug, Clone, Default)]
enum Drag {
    #[default]
    None,
    Select(usize),
    Pan(Point, f64),
    Tune { index: usize, y: f32, wanted: f32 },
}

#[derive(Default)]
struct State {
    drag: Drag,
    presses: Presses,
    modifiers: keyboard::Modifiers,
    layers: Layers,
}

impl Wave<'_> {
    fn left(&self) -> f32 {
        if self.editor.page == Page::Pitch { KEYS } else { 0.0 }
    }

    fn x(&self, frame: f64, width: f32) -> f32 {
        let left = self.left();
        left + ((frame - self.editor.from) / self.editor.span) as f32 * (width - left)
    }

    fn frame_at(&self, x: f32, width: f32) -> f64 {
        let left = self.left();
        self.editor.from + ((x - left) / (width - left)) as f64 * self.editor.span
    }

    fn keys(&self) -> (f32, f32) {
        let notes = self.editor.tune.iter().flat_map(|t: &Tune| &t.notes);
        let range = notes.fold((f32::MAX, f32::MIN), |(low, high), n| (low.min(n.key).min(n.wanted), high.max(n.key).max(n.wanted)));
        if range.0 > range.1 {
            return (47.5, 72.5);
        }
        let (low, high) = (range.0.floor() - 3.5, range.1.ceil() + 3.5);
        let more = ((18.0 - (high - low)) / 2.0).max(0.0).floor();
        (low - more, high + more)
    }

    fn y(&self, key: f32, height: f32) -> f32 {
        let (low, high) = self.keys();
        RULER + (high - key) / (high - low) * (height - RULER)
    }

    fn row(&self, height: f32) -> f32 {
        let (low, high) = self.keys();
        (height - RULER) / (high - low)
    }

    fn note_under(&self, at: Point, size: Size) -> Option<usize> {
        let notes = &self.editor.tune.as_ref()?.notes;
        let reach = (self.row(size.height) / 2.0).max(6.0);
        notes.iter().position(|n| {
            let (a, b) = (self.x(n.from as f64, size.width), self.x(n.to as f64, size.width));
            at.x >= a && at.x <= b && (self.y(n.wanted, size.height) - at.y).abs() <= reach
        })
    }

    fn draw_ruler(&self, frame: &mut Frame, size: Size) {
        let c = colors();
        let rate = self.editor.sound.rate as f64;
        let shown = self.editor.span / rate;
        let wide = (size.width - self.left()) as f64;
        let nice = [0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0, 300.0];
        let step = nice.into_iter().find(|s| s / shown * wide > 64.0).unwrap_or(600.0);
        frame.fill_rectangle(Point::ORIGIN, Size::new(size.width, RULER), c.panel);
        let mut number = (self.editor.from / rate / step).ceil() as u64;
        while number as f64 * step * rate <= self.editor.from + self.editor.span {
            let seconds = number as f64 * step;
            let x = self.x(seconds * rate, size.width);
            line(frame, Point::new(x, 12.0), Point::new(x, size.height), fade(c.line_soft, 0.8), 1.0);
            let text = if step < 0.1 { format!("{seconds:.3}") } else { format!("{seconds:.1}") };
            draw_text(frame, text, Point::new(x + 4.0, RULER / 2.0), 10.0, c.muted, Place::Left);
            number += 1;
        }
    }

    fn draw_wave(&self, frame: &mut Frame, size: Size) {
        let e = self.editor;
        let sides: Vec<&[f32]> = std::iter::once(&e.sound.left[..]).chain(e.sound.right.as_deref()).collect();
        let tall = (size.height - RULER) / sides.len() as f32;
        let per = e.span / (size.width - self.left()) as f64;
        for (number, side) in sides.iter().enumerate() {
            let middle = RULER + tall * (number as f32 + 0.5);
            let half = tall / 2.0 - 4.0;
            line(frame, Point::new(0.0, middle), Point::new(size.width, middle), fade(self.color, 0.35), 1.0);
            if per < 1.0 {
                let path = Path::new(|b| {
                    let first = e.from.floor().max(0.0) as usize;
                    let last = ((e.from + e.span).ceil() as usize + 1).min(side.len());
                    for (i, x) in side[first.min(last)..last].iter().enumerate() {
                        let at = Point::new(self.x((first + i) as f64, size.width), middle - x.clamp(-1.0, 1.0) * half);
                        if i == 0 { b.move_to(at) } else { b.line_to(at) }
                    }
                });
                frame.stroke(&path, Stroke::default().with_color(self.color).with_width(1.5));
                continue;
            }
            let mut x = self.left();
            while x < size.width {
                let (a, b) = (self.frame_at(x, size.width), self.frame_at(x + 1.0, size.width));
                let (low, high) = if per > DIRECT && sides.len() == 1 {
                    e.peaks.between(a, b)
                } else {
                    let (a, b) = (a.max(0.0) as usize, (b.max(0.0) as usize + 1).min(side.len()));
                    let step = ((b.saturating_sub(a)) / 64).max(1);
                    side[a.min(b)..b].iter().step_by(step).fold((0.0f32, 0.0f32), |(l, h), v| (l.min(*v), h.max(*v)))
                };
                let (top, bottom) = (middle - high.min(1.0) * half, middle - low.max(-1.0) * half);
                frame.fill_rectangle(Point::new(x, top), Size::new(1.0, (bottom - top).max(1.0)), self.color);
                x += 1.0;
            }
        }
    }

    fn draw_rows(&self, frame: &mut Frame, size: Size) {
        let c = colors();
        let (low, high) = self.keys();
        let tall = self.row(size.height);
        for key in low.ceil() as i32..=high.floor() as i32 {
            let y = self.y(key as f32, size.height) - tall / 2.0;
            let key = key.clamp(0, 127) as u8;
            if !is_black(key) {
                frame.fill_rectangle(Point::new(KEYS, y), Size::new(size.width - KEYS, tall), fade(c.surface, 0.5));
            }
            line(frame, Point::new(KEYS, y), Point::new(size.width, y), fade(c.line_soft, 0.5), 1.0);
            if tall > 11.0 || key.is_multiple_of(12) {
                draw_text(frame, key_name(key), Point::new(8.0, y + tall / 2.0), 10.0, c.muted, Place::Left);
            }
        }
    }

    fn draw_tune(&self, frame: &mut Frame, size: Size) {
        let c = colors();
        let Some(tune) = &self.editor.tune else { return };
        let tall = self.row(size.height);
        for note in &tune.notes {
            let (a, b) = (self.x(note.from as f64, size.width), self.x(note.to as f64, size.width));
            if b < KEYS || a > size.width {
                continue;
            }
            let moved = (note.wanted - note.key).abs() > 0.005;
            let color = if moved { c.accent } else { self.color };
            let y = self.y(note.wanted, size.height);
            let thick = tall.clamp(6.0, 22.0) * (0.5 + note.level.min(0.5));
            if moved {
                let old = self.y(note.key, size.height);
                line(frame, Point::new(a, old), Point::new(b, old), fade(self.color, 0.6), 1.0);
            }
            rounded(frame, Point::new(a, y - thick / 2.0), Size::new((b - a).max(2.0), thick), 4.0, fade(color, 0.45));
            let path = Path::new(|p| {
                for (i, key) in note.curve.iter().enumerate() {
                    let sung = note.wanted + (key - note.key) * (1.0 - self.editor.steady);
                    let at = Point::new(self.x((note.from + i * tune.hop) as f64, size.width), self.y(sung, size.height));
                    if i == 0 { p.move_to(at) } else { p.line_to(at) }
                }
            });
            frame.stroke(&path, Stroke::default().with_color(mix(color, c.text, 0.4)).with_width(1.6));
            if b - a > 30.0 {
                let cents = ((note.wanted - note.wanted.round()) * 100.0).round() as i32;
                let name = key_name(note.wanted.round().clamp(0.0, 127.0) as u8);
                let text = if cents == 0 { name } else { format!("{name} {cents:+}") };
                draw_text(frame, text, Point::new(a.max(KEYS) + 2.0, y - thick / 2.0 - 7.0), 10.0, c.soft, Place::Left);
            }
        }
    }
}

impl canvas::Program<Message> for Wave<'_> {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<Message>> {
        let send = |act: EditorAct| Some(canvas::Action::publish(Message::Editor(act)).and_capture());
        let size = bounds.size();
        let frame_at = |x: f32| self.frame_at(x, size.width).clamp(0.0, self.editor.sound.len() as f64) as usize;
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(bounds)?;
                let again = state.presses.is_double(at);
                if self.editor.page == Page::Pitch
                    && let Some(index) = self.note_under(at, size)
                {
                    let note = &self.editor.tune.as_ref()?.notes[index];
                    if again {
                        state.drag = Drag::None;
                        return send(EditorAct::Tune(index, None));
                    }
                    state.drag = Drag::Tune { index, y: at.y, wanted: note.wanted };
                    return send(EditorAct::Select(note.from, note.to));
                }
                if again {
                    state.drag = Drag::None;
                    return send(EditorAct::Select(0, self.editor.sound.len()));
                }
                let from = match state.modifiers.shift() {
                    true if frame_at(at.x) > self.editor.select.0 => self.editor.select.0,
                    true => self.editor.select.1,
                    false => frame_at(at.x),
                };
                state.drag = Drag::Select(from);
                send(EditorAct::Select(from, frame_at(at.x)))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle | mouse::Button::Right)) => {
                let at = cursor.position_in(bounds)?;
                state.drag = Drag::Pan(at, self.editor.from);
                Some(canvas::Action::capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let at = Point::new(position.x - bounds.x, position.y - bounds.y);
                match &state.drag {
                    Drag::None => None,
                    Drag::Select(from) => send(EditorAct::Select(*from, frame_at(at.x))),
                    Drag::Pan(start, from) => {
                        let by = (at.x - start.x) as f64 / (size.width - self.left()) as f64 * self.editor.span;
                        send(EditorAct::Look(from - by, self.editor.span))
                    }
                    Drag::Tune { index, y, wanted } => {
                        let by = (y - at.y) / self.row(size.height);
                        let new = wanted + by;
                        let new = if state.modifiers.alt() { new } else { new.round() };
                        (by.abs() > 0.15).then(|| send(EditorAct::Tune(*index, Some(new)))).flatten()
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(_)) => {
                let was = std::mem::take(&mut state.drag);
                (!matches!(was, Drag::None)).then(canvas::Action::capture)
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = cursor.position_in(bounds)?;
                let (x, y) = scroll_lines(delta);
                let e = self.editor;
                if state.modifiers.shift() || x != 0.0 {
                    let by = if x != 0.0 { x } else { y };
                    return send(EditorAct::Look(e.from - by as f64 * e.span * 0.08, e.span));
                }
                let center = self.frame_at(at.x, size.width);
                let span = (e.span * 0.8f64.powf(y as f64)).clamp(16.0, e.sound.len().max(1) as f64);
                send(EditorAct::Look(center - (center - e.from) * span / e.span, span))
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let size = bounds.size();
        let e = self.editor;
        let key = fingerprint((e.version, e.from.to_bits(), e.span.to_bits(), e.page == Page::Pitch, self.color.into_rgba8()));
        let back = |frame: &mut Frame| {
            frame.fill_rectangle(Point::ORIGIN, size, c.inset);
            if e.page == Page::Pitch {
                self.draw_rows(frame, size);
            }
            self.draw_ruler(frame, size);
        };
        let sound = |frame: &mut Frame| {
            match e.page {
                Page::Wave => self.draw_wave(frame, size),
                Page::Pitch => {
                    let area = Rectangle::new(Point::new(KEYS, RULER), Size::new(size.width - KEYS, size.height - RULER));
                    frame.with_clip(area, |frame| self.draw_tune(frame, size));
                }
            }
        };
        let mut drawn = state.layers.draw(key, renderer, size, &[&back, &sound]);
        let mut frame = Frame::new(renderer, size);
        let (a, b) = (self.x(e.select.0 as f64, size.width), self.x(e.select.1 as f64, size.width));
        let (left, right) = (a.max(self.left()), b.min(size.width));
        if e.has_part() && right > left {
            frame.fill_rectangle(Point::new(left, 0.0), Size::new(right - left, size.height), fade(c.accent, 0.16));
        }
        for x in [a, b].into_iter().filter(|x| *x >= self.left() && *x <= size.width) {
            line(&mut frame, Point::new(x, 0.0), Point::new(x, size.height), fade(c.accent, 0.8), 1.0);
        }
        if let Some(x) = e.playhead().map(|at| self.x(at, size.width)).filter(|x| *x >= self.left() && *x <= size.width) {
            line(&mut frame, Point::new(x, 0.0), Point::new(x, size.height), c.text, 1.5);
        }
        drawn.push(frame.into_geometry());
        drawn
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let Some(at) = cursor.position_in(bounds) else { return mouse::Interaction::default() };
        match state.drag {
            Drag::Pan(..) => mouse::Interaction::Grabbing,
            Drag::Tune { .. } => mouse::Interaction::ResizingVertically,
            _ if self.editor.page == Page::Pitch && self.note_under(at, bounds.size()).is_some() => mouse::Interaction::ResizingVertically,
            _ => mouse::Interaction::Text,
        }
    }
}

impl App {
    pub fn editor_view<'a>(&'a self, editor: &'a Editor) -> Element<'a, Message> {
        let c = colors();
        let act = |act: EditorAct| editor.busy.is_none().then_some(Message::Editor(act));
        let change = |name: &'static str, change: Change| text_button(name, Look::Raised, act(EditorAct::Change(change)));
        let page = |name: &'static str, page: Page| {
            text_button(name, if editor.page == page { Look::On } else { Look::Plain }, act(EditorAct::Page(page)))
        };
        let part = act(EditorAct::Copy).filter(|_| editor.has_part());
        let width = (self.current_size().width - 60.0).clamp(400.0, 1240.0);
        let plays = editor.playhead().is_some();
        let range = editor.range();
        let place = match editor.has_part() {
            true => format!("{:.3} s to {:.3} s, {:.3} s long", editor.seconds(range.start), editor.seconds(range.end), editor.seconds(range.len())),
            false => format!("{:.3} s, {:.0} Hz, {}", editor.seconds(range.len()), editor.sound.rate, if editor.sound.right.is_some() { "stereo" } else { "mono" }),
        };
        let bar = row![
            page("Wave", Page::Wave),
            page("Pitch", Page::Pitch),
            space::horizontal().width(8),
            icon_button(
                if plays { "stop" } else { "play" },
                "Listen to the selected part (Space)",
                if plays { Look::On } else { Look::Accent },
                Some(Message::Editor(if plays { EditorAct::Stop } else { EditorAct::Play })),
            ),
            icon_button("undo", "Undo (Ctrl+Z)", Look::Plain, act(EditorAct::Undo).filter(|_| editor.can_undo())),
            icon_button("redo", "Redo (Ctrl+Y)", Look::Plain, act(EditorAct::Redo).filter(|_| editor.can_redo())),
            icon_button("cut", "Cut (Ctrl+X)", Look::Plain, part.clone().map(|_| Message::Editor(EditorAct::Cut))),
            icon_button("copy", "Copy (Ctrl+C)", Look::Plain, part),
            text_button("Paste", Look::Plain, act(EditorAct::Paste).filter(|_| self.copied_sound.is_some())),
            space::horizontal(),
            label(editor.busy.unwrap_or_default(), SMALL, c.accent),
            label(place, SMALL, c.muted),
            icon_button("minus", "Show everything", Look::Plain, Some(Message::Editor(EditorAct::Look(0.0, f64::MAX)))),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let wave = canvas::Canvas::new(Wave { editor, color: c.audio }).width(Length::Fill).height(HEIGHT);
        let tools: Element<Message> = match editor.page {
            Page::Wave => {
                let gain = row![
                    label("Gain", SMALL, c.muted),
                    slider(-24.0..=24.0, editor.gain, |v| Message::Editor(EditorAct::Gain(v))).step(0.5f32).width(130),
                    label(format!("{:+.1} dB", editor.gain), SMALL, c.text).width(56),
                    text_button("Change the level", Look::Raised, act(EditorAct::Change(Change::Gain(editor.gain))).filter(|_| editor.gain != 0.0)),
                ]
                .spacing(8)
                .align_y(Alignment::Center);
                let parted = |name: &'static str, hint: &'static str, steady: bool| tip(text_button(name, Look::Raised, act(EditorAct::Split(steady))), hint);
                column![
                    row![
                        change("Keep only this", Change::Crop),
                        change("Delete", Change::Delete),
                        change("Silence", Change::Silence),
                        change("Fade in", Change::FadeIn),
                        change("Fade out", Change::FadeOut),
                        change("Normalise", Change::Normalise),
                        change("Reverse", Change::Reverse),
                        change("Trim the ends", Change::TrimEnds),
                    ]
                    .spacing(6)
                    .wrap()
                    .vertical_spacing(6),
                    row![
                        change("Flip", Change::Invert),
                        change("Swap sides", Change::SwapSides),
                        change("Mono", Change::Mono),
                        change("Remove the middle", Change::WithoutMiddle),
                        change("Centre the line", Change::CentreLine),
                        parted("Only the tones", "Takes out drum hits and other sudden sounds", true),
                        parted("Only the hits", "Takes out tones and other steady sounds", false),
                    ]
                    .spacing(6)
                    .wrap()
                    .vertical_spacing(6),
                    gain,
                ]
                .spacing(8)
                .into()
            }
            Page::Pitch => {
                let roots: Vec<Named<u8>> = ROOTS.iter().enumerate().map(|(i, name)| Named(i as u8, name.to_string())).collect();
                let root = roots.get(self.notes.root as usize).cloned();
                let count = editor.tune.as_ref().map_or(0, |t| t.notes.len());
                column![
                    row![
                        text_button("Move to the scale", Look::Raised, act(EditorAct::FitScale).filter(|_| count > 0)),
                        choose(roots, root, 70, |r| Message::Notes(NotesAct::Root(r.0))),
                        choose(Scale::ALL.to_vec(), Some(self.notes.note_scale), 150, |s| Message::Notes(NotesAct::Scale(s))),
                        space::horizontal().width(10),
                        label("Hold still", SMALL, c.muted),
                        slider(0.0..=1.0, editor.steady, |v| Message::Editor(EditorAct::Steady(v))).step(0.01f32).width(130),
                        label(format!("{:.0} %", editor.steady * 100.0), SMALL, c.text).width(44),
                        text_button("Apply", Look::Raised, act(EditorAct::Apply).filter(|_| editor.is_tuned())),
                        text_button("Write as notes", Look::Raised, act(EditorAct::WriteNotes).filter(|_| count > 0)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .wrap()
                    .vertical_spacing(6),
                    label(
                        format!("{count} notes. Drag a note up or down, with Alt for steps smaller than a semitone. Double-click puts it back. This works for one voice at a time."),
                        SMALL,
                        c.muted
                    ),
                ]
                .spacing(8)
                .into()
            }
        };
        let body = column![bar, container(wave).style(theme::inset), tools].spacing(10);
        let keep = |name: &'static str, look: Look, keep: Keep| text_button(name, look, act(EditorAct::Keep(keep)).filter(|_| editor.is_changed()));
        let mut buttons: Vec<Element<Message>> = Vec::new();
        if editor.leaving {
            buttons.push(container(label("The changes are not kept yet.", TEXT, c.warm)).padding([6, 4]).into());
        }
        buttons.extend([
            text_button(if editor.leaving { "Close without keeping" } else { "Close" }, Look::Raised, Some(Message::CloseDialog)),
            keep("New channel", Look::Raised, Keep::Channel),
            keep("Add to the song", Look::Raised, Keep::Song),
            tip(keep("Replace the sound", Look::Accent, Keep::Replace), "Every clip and channel with this sound gets the new one. The old file stays."),
        ]);
        crate::dialogs::frame(editor.name.clone(), width, body.into(), buttons)
    }
}
