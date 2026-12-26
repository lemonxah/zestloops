use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{column, container, row, space};
use iced::{Alignment, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use zeststepper_dsp::analysis::{Loudness, Reading, SILENCE, SPECTRUM, Spectrum, bands, correlation, stereo_point};
use zeststepper_dsp::effects::tuner::Detector;
use zeststepper_engine::PluginOwner;
use zeststepper_model::TrackId;

use crate::app::App;
use crate::device_view::Named;
use crate::kit::{Place, SMALL, TEXT, choose, draw_text, label, line, rounded, text_button};
use crate::message::{Dock, Message};
use crate::notes::key_name;
use crate::theme::{self, Look, colors, fade};

pub const BANDS: usize = 320;
const FLOOR: f32 = -84.0;
const FALL: f32 = 1.4;
const THIN: usize = 2;

pub struct Analyser {
    rate: f32,
    held: Vec<[f32; 4]>,
    spectrum: Spectrum,
    loudness: Loudness,
    detector: Detector,
    pub levels: Vec<f32>,
    pub tops: Vec<f32>,
    pub reading: Reading,
    pub correlation: f32,
    pub pitch: Option<f32>,
    pub on_focus: bool,
}

impl Analyser {
    pub fn new(rate: f32) -> Self {
        let loudness = Loudness::new(rate);
        Self {
            rate,
            held: vec![[0.0; 4]; SPECTRUM],
            spectrum: Spectrum::default(),
            reading: loudness.reading(),
            loudness,
            detector: Detector::new(rate / THIN as f32),
            levels: vec![SILENCE; BANDS],
            tops: vec![SILENCE; BANDS],
            correlation: 0.0,
            pitch: None,
            on_focus: false,
        }
    }

    pub fn restart(&mut self) {
        *self = Self { on_focus: self.on_focus, ..Self::new(self.rate) };
    }

    pub fn side(&self, side: usize) -> Vec<f32> {
        let at = side + if self.on_focus { 2 } else { 0 };
        self.held.iter().map(|f| f[at]).collect()
    }

    fn push(&mut self, new: &[[f32; 4]]) {
        for frame in new {
            self.loudness.push(frame[0], frame[1]);
        }
        let kept = new.len().min(SPECTRUM);
        self.held.drain(..kept);
        self.held.extend_from_slice(&new[new.len() - kept..]);
    }

    fn show(&mut self) {
        let (left, right) = (self.side(0), self.side(1));
        let both: Vec<f32> = left.iter().zip(&right).map(|(a, b)| (a + b) / 2.0).collect();
        let now = bands(&self.spectrum.read(&both), self.rate, BANDS);
        for ((level, top), new) in self.levels.iter_mut().zip(&mut self.tops).zip(now) {
            *level = new.max(*level - FALL);
            *top = new.max(*top - FALL * 0.1);
        }
        self.correlation += (correlation(&left, &right) - self.correlation) * 0.2;
        let from = both.len() - (1024 + 400) * THIN;
        self.detector.load(|i| (both[from + i * THIN] + both[from + i * THIN + 1]) / 2.0);
        self.pitch = self.detector.hertz(0.12);
        self.reading = self.loudness.reading();
    }
}

fn hertz_marks(frame: &mut Frame, size: Size) {
    let c = colors();
    for (mark, name) in [(50.0, "50"), (100.0, "100"), (200.0, "200"), (500.0, "500"), (1000.0, "1k"), (2000.0, "2k"), (5000.0, "5k"), (10_000.0, "10k")] {
        let x = (mark / 20.0f32).log(1000.0) * size.width;
        line(frame, Point::new(x, 0.0), Point::new(x, size.height), c.line_soft, 1.0);
        draw_text(frame, name, Point::new(x + 3.0, size.height - 8.0), 10.0, c.faint, Place::Left);
    }
}

fn band_path(levels: &[f32], size: Size, closed: bool) -> Path {
    let at = |i: usize, level: f32| {
        let unit = ((level - FLOOR) / -FLOOR).clamp(0.0, 1.05);
        Point::new(i as f32 / (levels.len() - 1).max(1) as f32 * size.width, size.height * (1.0 - unit * 0.94))
    };
    Path::new(|b| {
        b.move_to(if closed { Point::new(0.0, size.height) } else { at(0, levels[0]) });
        levels.iter().enumerate().for_each(|(i, l)| b.line_to(at(i, *l)));
        if closed {
            b.line_to(Point::new(size.width, size.height));
            b.close();
        }
    })
}

pub fn draw_levels(frame: &mut Frame, levels: &[f32], size: Size, color: Color) {
    frame.fill(&band_path(levels, size, true), color);
}

struct Bands {
    levels: Vec<f32>,
    tops: Vec<f32>,
}

impl canvas::Program<Message> for Bands {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let size = bounds.size();
        let mut frame = Frame::new(renderer, size);
        rounded(&mut frame, Point::ORIGIN, size, 4.0, c.inset);
        for db in [-12, -24, -36, -48, -60, -72] {
            let y = size.height * (1.0 - (db as f32 - FLOOR) / -FLOOR * 0.94);
            line(&mut frame, Point::new(0.0, y), Point::new(size.width, y), c.line_soft, 1.0);
            draw_text(&mut frame, format!("{db}"), Point::new(size.width - 4.0, y - 6.0), 10.0, c.faint, Place::Right);
        }
        hertz_marks(&mut frame, size);
        draw_levels(&mut frame, &self.levels, size, fade(c.accent, 0.35));
        frame.stroke(&band_path(&self.levels, size, false), Stroke::default().with_color(c.accent).with_width(1.4));
        frame.stroke(&band_path(&self.tops, size, false), Stroke::default().with_color(fade(c.text, 0.35)).with_width(1.0));
        if let Some(at) = cursor.position_in(bounds) {
            let hertz = 20.0 * 1000f32.powf(at.x / size.width);
            let level = FLOOR + (1.0 - at.y / size.height) / 0.94 * -FLOOR;
            line(&mut frame, Point::new(at.x, 0.0), Point::new(at.x, size.height), c.line, 1.0);
            let key = 69.0 + 12.0 * (hertz / 440.0).log2();
            let text = format!("{hertz:.0} Hz  {}  {level:.0} dB", key_name(key.round().clamp(0.0, 127.0) as u8));
            let place = if at.x > size.width * 0.7 { Place::Right } else { Place::Left };
            draw_text(&mut frame, text, Point::new(at.x + if place == Place::Right { -8.0 } else { 8.0 }, 12.0), 11.0, c.text, place);
        }
        vec![frame.into_geometry()]
    }
}

struct Scope {
    left: Vec<f32>,
    right: Vec<f32>,
}

impl canvas::Program<Message> for Scope {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let size = bounds.size();
        let mut frame = Frame::new(renderer, size);
        rounded(&mut frame, Point::ORIGIN, size, 4.0, c.inset);
        let middle = size.height / 2.0;
        line(&mut frame, Point::new(0.0, middle), Point::new(size.width, middle), c.line, 1.0);
        let shown = self.left.len() / 2;
        let rising = |i: &usize| self.left[*i - 1] <= 0.0 && self.left[*i] > 0.0;
        let from = (1..shown).find(rising).unwrap_or(0);
        for (side, color) in [(&self.right, fade(c.audio, 0.7)), (&self.left, c.accent)] {
            let at = |i: usize| {
                Point::new(i as f32 / shown as f32 * size.width, middle - side[from + i].clamp(-1.0, 1.0) * (middle - 4.0))
            };
            let path = Path::new(|b| {
                b.move_to(at(0));
                (1..shown).step_by(2).for_each(|i| b.line_to(at(i)));
            });
            frame.stroke(&path, Stroke::default().with_color(color).with_width(1.3));
        }
        vec![frame.into_geometry()]
    }
}

struct Field {
    left: Vec<f32>,
    right: Vec<f32>,
    correlation: f32,
}

impl canvas::Program<Message> for Field {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let size = bounds.size();
        let mut frame = Frame::new(renderer, size);
        rounded(&mut frame, Point::ORIGIN, size, 4.0, c.inset);
        let middle = Point::new(size.width / 2.0, (size.height - 16.0) / 2.0);
        let reach = middle.x.min(middle.y) - 4.0;
        for (x, y) in [(1.0, 1.0), (1.0, -1.0)] {
            let edge = reach * 0.7;
            line(&mut frame, Point::new(middle.x - x * edge, middle.y - y * edge), Point::new(middle.x + x * edge, middle.y + y * edge), c.line_soft, 1.0);
        }
        for (l, r) in self.left.iter().zip(&self.right).step_by(3) {
            let (x, y) = stereo_point(*l, *r);
            let at = Point::new(middle.x + x.clamp(-1.0, 1.0) * reach, middle.y - y.clamp(-1.0, 1.0) * reach);
            frame.fill_rectangle(at, Size::new(1.4, 1.4), fade(c.accent, 0.6));
        }
        let y = size.height - 9.0;
        line(&mut frame, Point::new(8.0, y), Point::new(size.width - 8.0, y), c.line, 2.0);
        let x = 8.0 + (self.correlation + 1.0) / 2.0 * (size.width - 16.0);
        let color = if self.correlation < 0.0 { c.danger } else { c.accent };
        frame.fill(&Path::circle(Point::new(x, y), 4.0), color);
        vec![frame.into_geometry()]
    }
}

struct Needle {
    cents: Option<f32>,
}

impl canvas::Program<Message> for Needle {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let c = colors();
        let size = bounds.size();
        let mut frame = Frame::new(renderer, size);
        let y = size.height / 2.0;
        line(&mut frame, Point::new(4.0, y), Point::new(size.width - 4.0, y), c.line, 2.0);
        line(&mut frame, Point::new(size.width / 2.0, y - 6.0), Point::new(size.width / 2.0, y + 6.0), c.soft, 1.5);
        if let Some(cents) = self.cents {
            let x = size.width / 2.0 + cents / 50.0 * (size.width / 2.0 - 6.0);
            let color = if cents.abs() < 5.0 { c.accent } else { c.warm };
            frame.fill(&Path::circle(Point::new(x, y), 5.0), color);
        }
        vec![frame.into_geometry()]
    }
}

fn shown_level(level: f32, unit: &str) -> String {
    if level <= -90.0 { "-".into() } else { format!("{level:.1} {unit}") }
}

impl App {
    pub fn listen_to_sound(&mut self) {
        let project = self.history.project();
        let analyses = self.shows(Dock::Analysis);
        let focus = if analyses && self.track != project.master().id {
            Some((self.track, None))
        } else if !analyses && self.shows(Dock::Device) && self.sound_clip.is_none() {
            self.slot.and_then(|slot| {
                let track = project.tracks.iter().find(|t| t.slots.iter().any(|s| s.id == slot))?;
                Some((track.id, Some(slot)))
            })
        } else {
            None
        };
        self.controller.focus(focus);
        self.analyser.on_focus = focus.is_some();
        if self.analyser.rate != self.controller.rate() {
            self.analyser.rate = self.controller.rate();
            self.analyser.restart();
        }
        let count = self.controller.tap.slots();
        if count == 0 {
            return;
        }
        let Ok(chunk) = self.controller.tap.read_chunk(count) else { return };
        let (first, second) = chunk.as_slices();
        let new = [first, second].concat();
        chunk.commit_all();
        self.analyser.push(&new);
        if self.shows(Dock::Analysis) || self.shows_equaliser() {
            self.analyser.show();
        }
    }

    pub fn shows_equaliser(&self) -> bool {
        let kind = |id| match self.project().slot(id).map(|s| &s.device) {
            Some(zeststepper_model::Device::BuiltIn { kind, .. }) => kind == "eq",
            _ => false,
        };
        self.shows(Dock::Device) && self.slot.is_some_and(kind)
    }

    pub fn levels_behind(&self, owner: PluginOwner) -> Option<Vec<f32>> {
        (matches!(owner, PluginOwner::Slot(_)) && self.analyser.on_focus).then(|| self.analyser.levels.clone())
    }

    pub fn analysis_view(&self) -> Element<'_, Message> {
        let c = colors();
        let a = &self.analyser;
        let project = self.project();
        let tracks: Vec<Named<TrackId>> = project.tracks.iter().map(|t| Named(t.id, t.name.clone())).collect();
        let chosen = tracks.iter().find(|t| t.0 == self.track).cloned();
        let value = |name: &'static str, text: String, strong: bool| {
            row![label(name, SMALL, c.muted), space::horizontal(), label(text, if strong { 15.0 } else { TEXT }, c.text)]
                .align_y(Alignment::Center)
        };
        let r = a.reading;
        let key = a.pitch.map(|hertz| 69.0 + 12.0 * (hertz / 440.0).log2());
        let note = key.map_or("-".to_string(), |k| key_name(k.round().clamp(0.0, 127.0) as u8));
        let hertz = a.pitch.map_or(String::new(), |h| format!("{h:.1} Hz"));
        let cents = key.map(|k| (k - k.round()) * 100.0);
        let loud = container(
            column![
                row![label("Loudness of the master", TEXT, c.soft), space::horizontal(), text_button("Restart", Look::Raised, Some(Message::RestartLoudness))]
                    .align_y(Alignment::Center),
                value("Whole song", shown_level(r.whole, "LUFS"), true),
                value("Last 3 seconds", shown_level(r.short, "LUFS"), false),
                value("Now", shown_level(r.momentary, "LUFS"), false),
                value("Range", if r.whole <= -90.0 { "-".into() } else { format!("{:.1} LU", r.range.max(0.0)) }, false),
                value("True peak", shown_level(r.peak, "dB"), false),
            ]
            .spacing(6),
        )
        .padding(10)
        .style(theme::surface);
        let tuner = container(
            column![
                row![label("Tuner", TEXT, c.soft), space::horizontal(), label(hertz, SMALL, c.muted)].align_y(Alignment::Center),
                row![label(note, 20.0, c.text), canvas::Canvas::new(Needle { cents }).width(Length::Fill).height(24)]
                    .spacing(12)
                    .align_y(Alignment::Center),
            ]
            .spacing(4),
        )
        .padding(10)
        .style(theme::surface);
        let source = row![label("Listen to", SMALL, c.muted), choose(tracks, chosen, 190, |t| Message::Track(t.0))]
            .spacing(8)
            .align_y(Alignment::Center);
        let spectrum = canvas::Canvas::new(Bands { levels: a.levels.clone(), tops: a.tops.clone() });
        let (left, right) = (a.side(0), a.side(1));
        let scope = canvas::Canvas::new(Scope { left: left.clone(), right: right.clone() });
        let field = canvas::Canvas::new(Field { left, right, correlation: a.correlation });
        let graphs = column![
            spectrum.width(Length::Fill).height(Length::FillPortion(3)),
            row![scope.width(Length::Fill).height(Length::Fill), field.width(150).height(Length::Fill)]
                .spacing(8)
                .height(Length::FillPortion(2)),
        ]
        .spacing(8);
        let numbers = iced::widget::scrollable(column![source, loud, tuner].spacing(8).width(262)).style(theme::scroll);
        row![graphs, numbers].spacing(12).padding(10).height(Length::Fill).into()
    }
}
