use std::sync::Arc;

use iced::widget::canvas::{self, Geometry};
use iced::widget::{column, row, text_input};
use iced::{Element, Length, Rectangle, Renderer, Task, Theme, mouse};
use rhai::{AST, Dynamic, Engine, Scope};
use zeststepper_dsp::ParamSpec;
use zeststepper_model::{Automation, AutomationId, ClipSource, Curve, Meter, Point, TICKS_PER_STEP, Tick};

use crate::app::App;
use crate::dialogs::{Dialog, INPUT_ID, frame};
use crate::edit::focus_input;
use crate::kit::{SMALL, TEXT, label, text_button};
use crate::message::Message;
use crate::motion_view::Bends;
use crate::theme::{self, Look, colors, rgb};

const MOST_LOOKS: Tick = 2048;
const SMALLEST: f32 = 0.002;
const JUMP: f32 = 0.08;
const WORK: u64 = 4000;

pub const EXAMPLES: [(&str, &str); 8] = [
    ("Rise", "x"),
    ("Slow rise", "x * x"),
    ("Wave, one bar", "sine(bar)"),
    ("Growing wave", "sine(beat) * x"),
    ("Pumping", "min(1.0, beat % 1.0 * 1.5)"),
    ("Random steps", "noise(beat * 2)"),
    ("On and off", "if beat % 2.0 < 1.0 { 1 } else { 0.2 }"),
    ("Upside down", "1 - y"),
];

type Wave = fn(f64) -> f64;

struct Formula {
    engine: Engine,
    ast: AST,
}

fn noise(at: f64) -> f64 {
    let mut x = (at.floor() as i64 as u64).wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

impl Formula {
    fn new(text: &str) -> Result<Self, String> {
        let mut engine = Engine::new();
        engine.set_max_operations(WORK).set_max_call_levels(8).set_max_expr_depths(64, 64).set_max_string_size(256).set_max_array_size(256);
        let waves: [(&str, Wave); 5] = [
            ("sine", |t| 0.5 - 0.5 * (t * std::f64::consts::TAU).cos()),
            ("saw", |t| t.rem_euclid(1.0)),
            ("square", |t| if t.rem_euclid(1.0) < 0.5 { 1.0 } else { 0.0 }),
            ("triangle", |t| 1.0 - (t.rem_euclid(1.0) * 2.0 - 1.0).abs()),
            ("noise", noise),
        ];
        for (name, wave) in waves {
            engine.register_fn(name, wave);
            engine.register_fn(name, move |t: i64| wave(t as f64));
        }
        let ast = engine.compile(text).map_err(|e| e.to_string())?;
        Ok(Self { engine, ast })
    }

    fn at(&self, tick: f64, length: Tick, meter: Meter, old: f32) -> Result<f32, String> {
        let mut scope = Scope::new();
        let values = [
            ("x", tick / length.max(1) as f64),
            ("beat", tick / meter.ticks_per_beat() as f64),
            ("bar", tick / meter.ticks_per_bar() as f64),
            ("y", old as f64),
        ];
        for (name, value) in values {
            scope.push_constant(name, value);
        }
        let value: Dynamic = self.engine.eval_ast_with_scope(&mut scope, &self.ast).map_err(|e| e.to_string())?;
        let on = value.as_bool().map(|on| on as u8 as f64);
        let value = value.as_float().or_else(|_| value.as_int().map(|v| v as f64)).or(on);
        let value = value.map_err(|_| "The formula has to give a number".to_string())?;
        if value.is_finite() { Ok(value.clamp(0.0, 1.0) as f32) } else { Err("The formula divides by zero".into()) }
    }
}

fn thin(points: &[(Tick, f32)], keep: &mut Vec<(Tick, f32)>) {
    let (Some(first), Some(last)) = (points.first(), points.last()) else { return };
    let line = |tick: Tick| first.1 + (last.1 - first.1) * (tick - first.0) as f32 / (last.0 - first.0).max(1) as f32;
    let off = |i: &usize| (points[*i].1 - line(points[*i].0)).abs();
    match (1..points.len().saturating_sub(1)).max_by(|a, b| off(a).total_cmp(&off(b))) {
        Some(worst) if off(&worst) > SMALLEST => {
            thin(&points[..=worst], keep);
            thin(&points[worst..], keep);
        }
        _ => keep.push(*last),
    }
}

pub fn draw(text: &str, length: Tick, meter: Meter, old: impl Fn(f64) -> f32) -> Result<Vec<(Tick, f32)>, String> {
    let formula = Formula::new(text)?;
    let at = |tick: Tick| formula.at(tick as f64, length, meter, old(tick as f64)).map(|value| (tick, value));
    let every = (TICKS_PER_STEP / 8).max(length.div_ceil(MOST_LOOKS)) as usize;
    let mut all = vec![at(0)?];
    for tick in (every as Tick..length).step_by(every).chain([length]) {
        let next = at(tick)?;
        let (mut a, mut b) = (all[all.len() - 1], next);
        if (a.1 - b.1).abs() > JUMP {
            while b.0 - a.0 > 1 {
                let middle = at((a.0 + b.0) / 2)?;
                if (middle.1 - a.1).abs() > (b.1 - middle.1).abs() { b = middle } else { a = middle }
            }
            all.extend([a, b]);
        }
        all.push(next);
    }
    all.dedup_by_key(|p| p.0);
    let mut points = vec![all[0]];
    thin(&all, &mut points);
    Ok(points)
}

#[derive(Debug, Clone)]
pub struct Draft {
    pub id: AutomationId,
    pub text: String,
    pub error: Option<String>,
    pub points: Vec<Point>,
}

struct Preview(Bends);

impl canvas::Program<Message> for Preview {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        self.0.draw(&Default::default(), renderer, theme, bounds, cursor)
    }
}

impl App {
    fn automation_place(&self, id: AutomationId) -> Option<(Arc<Automation>, ParamSpec, Tick)> {
        let project = self.project();
        let clips = project.clips.iter().filter(|c| c.source == ClipSource::Automation(id));
        let in_song = clips.map(|c| c.offset + c.length).max();
        let pattern = project.patterns.iter().find(|p| p.moves.iter().any(|m| m.id == id));
        let automation = pattern.and_then(|p| p.moves.iter().find(|m| m.id == id)).or_else(|| project.automation(id))?.clone();
        let length = in_song.or(pattern.map(|p| p.length())).unwrap_or(automation.length()).max(TICKS_PER_STEP);
        let spec = self.automation_spec(&automation);
        Some((automation, spec, length))
    }

    fn drawn(&self, id: AutomationId, text: &str) -> Result<Vec<Point>, String> {
        let (automation, spec, length) = self.automation_place(id).ok_or("The automation is gone")?;
        let old = |tick: f64| spec.to_unit(automation.value_at(tick));
        let points = draw(text, length, self.project().meter, old)?;
        Ok(points.into_iter().map(|(tick, value)| Point { tick, value: spec.from_unit(value), curve: Curve::Linear }).collect())
    }

    pub fn open_formula(&mut self, id: AutomationId) -> Task<Message> {
        self.write_formula(id, EXAMPLES[2].1.into());
        focus_input()
    }

    pub fn write_formula(&mut self, id: AutomationId, text: String) {
        let old = match self.dialog.take() {
            Some(Dialog::Formula(draft)) if draft.id == id => draft.points,
            _ => Vec::new(),
        };
        let (points, error) = match self.drawn(id, &text) {
            Ok(points) => (points, None),
            Err(error) => (old, Some(error)),
        };
        self.dialog = Some(Dialog::Formula(Draft { id, text, error, points }));
    }

    pub fn use_formula(&mut self, draft: Draft) {
        if let Some(error) = &draft.error {
            self.error(error.clone());
            self.dialog = Some(Dialog::Formula(draft));
            return;
        }
        self.edit("Draw automation with a formula", |p| {
            let own = p.patterns.iter_mut().find(|p| p.moves.iter().any(|m| m.id == draft.id));
            if let Some(pattern) = own {
                let moves = Arc::make_mut(pattern).moves.iter_mut();
                moves.filter(|m| m.id == draft.id).for_each(|m| Arc::make_mut(m).points.clone_from(&draft.points));
            } else if let Some(automation) = p.automation_mut(draft.id) {
                automation.points.clone_from(&draft.points);
            }
        });
    }

    pub fn formula_view<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let c = colors();
        let Some((automation, spec, length)) = self.automation_place(draft.id) else { return iced::widget::space::horizontal().into() };
        let name = automation.name.clone();
        let drawn = Automation { points: draft.points.clone(), ..(*automation).clone() };
        let bends = Bends { color: rgb(drawn.color), automation: Arc::new(drawn), spec, length, grid: 1, playhead: None, dots: false };
        let example = |(name, text): (&'static str, &'static str)| -> Element<'a, Message> {
            text_button(name, if draft.text == text { Look::On } else { Look::Raised }, Some(Message::Text(text.into())))
        };
        let input = text_input("Formula", &draft.text)
            .id(INPUT_ID)
            .on_input(Message::Text)
            .on_submit(Message::Submit)
            .size(TEXT)
            .padding(8)
            .style(theme::input);
        let state = match &draft.error {
            Some(error) => label(error.clone(), SMALL, c.danger),
            None => label(format!("{} points", draft.points.len()), SMALL, c.muted),
        };
        let words = "x goes from 0 to 1, beat and bar count from the start, y is the value it has now.  \
            sine  saw  square  triangle  noise  min  max  abs  sqrt";
        let body = column![
            canvas::Canvas::new(Preview(bends)).width(Length::Fill).height(150),
            input,
            state,
            row(EXAMPLES.map(example)).spacing(6).wrap().vertical_spacing(6),
            label(words, SMALL, c.faint),
        ]
        .spacing(10);
        let buttons = vec![
            text_button("Cancel", Look::Raised, Some(Message::CloseDialog)),
            text_button("Draw", Look::Accent, draft.error.is_none().then_some(Message::Submit)),
        ];
        frame(format!("Formula for {name}"), 640.0, body.into(), buttons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: Tick = 3840;

    fn drawn(text: &str) -> Result<Vec<(Tick, f32)>, String> {
        draw(text, BAR, Meter::new(4, 4), |tick| (tick / BAR as f64) as f32)
    }

    fn at(points: &[(Tick, f32)], tick: Tick) -> f32 {
        let after = points.iter().position(|p| p.0 >= tick).unwrap();
        let (b, a) = (points[after], points[after.saturating_sub(1)]);
        a.1 + (b.1 - a.1) * (tick - a.0) as f32 / (b.0 - a.0).max(1) as f32
    }

    #[test]
    fn a_formula_becomes_few_points() {
        assert_eq!(drawn("x").unwrap(), [(0, 0.0), (BAR, 1.0)]);
        assert_eq!(drawn("0.5").unwrap(), [(0, 0.5), (BAR, 0.5)]);
        assert_eq!(drawn("1 - y").unwrap(), [(0, 1.0), (BAR, 0.0)]);
        assert_eq!(drawn("5").unwrap(), [(0, 1.0), (BAR, 1.0)]);
        assert_eq!(drawn("x > 2").unwrap(), [(0, 0.0), (BAR, 0.0)]);
        let steps = drawn("if beat % 2.0 < 1.0 { 1 } else { 0 }").unwrap();
        assert_eq!(steps, [(0, 1.0), (959, 1.0), (960, 0.0), (1919, 0.0), (1920, 1.0), (2879, 1.0), (2880, 0.0), (3839, 0.0), (BAR, 1.0)]);
        let wave = drawn("sine(bar)").unwrap();
        assert!((10..80).contains(&wave.len()), "{}", wave.len());
        for tick in (0..BAR).step_by(77) {
            let wanted = 0.5 - 0.5 * (tick as f32 / BAR as f32 * std::f32::consts::TAU).cos();
            assert!((at(&wave, tick) - wanted).abs() < 0.01, "{tick}");
        }
    }

    #[test]
    fn mistakes_in_a_formula_are_told() {
        for text in ["", "x +", "nothing(x)", "\"text\"", "1.0 / 0.0", "loop { }", "import \"/etc/passwd\" as a; 1"] {
            assert!(drawn(text).is_err(), "{text}: {:?}", drawn(text));
        }
    }

    #[test]
    fn the_examples_work() {
        for (name, text) in EXAMPLES {
            let points = drawn(text).unwrap();
            assert!(points.len() > 1 && points.iter().any(|p| p.1 != points[0].1), "{name}");
        }
    }
}
