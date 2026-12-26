use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rhai::module_resolvers::DummyModuleResolver;
use rhai::{Array, Dynamic, Engine, Scope};
use zeststepper_model::note_tools::Scale;
use zeststepper_model::{Meter, Note, TICKS_PER_QUARTER, Tick};

const LONGEST: Duration = Duration::from_secs(3);
const MOST_NOTES: usize = 20_000;
const MOST_TEXT: usize = 4_000;
const MOST_KNOBS: usize = 16;

pub const BUILT_IN: [(&str, &str); 8] = [
    ("Build chords", include_str!("../scripts/Build chords.rhai")),
    ("Crescendo", include_str!("../scripts/Crescendo.rhai")),
    ("Double an octave", include_str!("../scripts/Double an octave.rhai")),
    ("Echo", include_str!("../scripts/Echo.rhai")),
    ("Even hits", include_str!("../scripts/Even hits.rhai")),
    ("Late off-beats", include_str!("../scripts/Late off-beats.rhai")),
    ("Random melody", include_str!("../scripts/Random melody.rhai")),
    ("Thin out", include_str!("../scripts/Thin out.rhai")),
];

#[derive(Debug, Clone, Copy)]
pub struct Context {
    pub grid: Tick,
    pub length: Tick,
    pub meter: Meter,
    pub bpm: f64,
    pub root: u8,
    pub scale: Scale,
    pub seed: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Whole,
    Real,
    Switch,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Knob {
    pub name: String,
    pub value: f64,
    pub low: f64,
    pub high: f64,
    pub kind: Kind,
}

#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub notes: Vec<Note>,
    pub knobs: Vec<Knob>,
    pub printed: String,
    pub error: Option<String>,
}

#[derive(Clone)]
struct Handle(Rc<Cell<Note>>);

impl Handle {
    fn new(note: Note) -> Self {
        Self(Rc::new(Cell::new(note)))
    }

    fn change(&self, change: impl FnOnce(&mut Note)) {
        let mut note = self.0.get();
        change(&mut note);
        self.0.set(note);
    }
}

fn tick(value: f64) -> Tick {
    if value.is_finite() { value.round().clamp(0.0, u32::MAX as f64 / 4.0) as Tick } else { 0 }
}

type Get = fn(&Note) -> f64;
type Set = fn(&mut Note, f64);

const WHOLE: [(&str, Get, Set); 3] = [
    ("start", |n| n.start as f64, |n, v| n.start = tick(v)),
    ("length", |n| n.length as f64, |n, v| n.length = tick(v).max(1)),
    ("key", |n| n.key as f64, |n, v| n.key = v.round().clamp(0.0, 127.0) as u8),
];

const REAL: [(&str, Get, Set); 9] = [
    ("velocity", |n| n.velocity as f64, |n, v| n.velocity = v.clamp(0.02, 1.0) as f32),
    ("pan", |n| n.pan as f64, |n, v| n.pan = v.clamp(-1.0, 1.0) as f32),
    ("fine", |n| n.fine as f64, |n, v| n.fine = v.clamp(-100.0, 100.0) as f32),
    ("chance", |n| n.chance as f64, |n, v| n.chance = v.clamp(0.0, 1.0) as f32),
    ("release", |n| n.release as f64, |n, v| n.release = v.clamp(-1.0, 1.0) as f32),
    ("cutoff", |n| n.cutoff as f64, |n, v| n.cutoff = v.clamp(-1.0, 1.0) as f32),
    ("resonance", |n| n.resonance as f64, |n, v| n.resonance = v.clamp(-1.0, 1.0) as f32),
    ("x", |n| n.x as f64, |n, v| n.x = v.clamp(-1.0, 1.0) as f32),
    ("y", |n| n.y as f64, |n, v| n.y = v.clamp(-1.0, 1.0) as f32),
];

fn register_note(engine: &mut Engine) {
    engine.register_type_with_name::<Handle>("Note");
    for (name, get, set) in WHOLE {
        engine.register_get(name, move |n: &mut Handle| get(&n.0.get()) as i64);
        engine.register_set(name, move |n: &mut Handle, v: i64| n.change(|n| set(n, v as f64)));
        engine.register_set(name, move |n: &mut Handle, v: f64| n.change(|n| set(n, v)));
    }
    for (name, get, set) in REAL {
        engine.register_get(name, move |n: &mut Handle| get(&n.0.get()));
        engine.register_set(name, move |n: &mut Handle, v: i64| n.change(|n| set(n, v as f64)));
        engine.register_set(name, move |n: &mut Handle, v: f64| n.change(|n| set(n, v)));
    }
    engine.register_get("end", |n: &mut Handle| n.0.get().end() as i64);
    engine.register_get("slide", |n: &mut Handle| n.0.get().slide);
    engine.register_set("slide", |n: &mut Handle, on: bool| n.change(|n| n.slide = on));
    engine.register_get("mute", |n: &mut Handle| n.0.get().mute);
    engine.register_set("mute", |n: &mut Handle, on: bool| n.change(|n| n.mute = on));
    engine.register_fn("copy", |n: &mut Handle| Handle::new(n.0.get()));
    engine.register_fn("note", |key: i64, start: i64, length: i64| {
        Handle::new(Note::new(tick(start as f64), tick(length as f64).max(1), key.clamp(0, 127) as u8))
    });
    let text = |n: &mut Handle| {
        let n = n.0.get();
        format!("note(key {}, start {}, length {})", n.key, n.start, n.length)
    };
    engine.register_fn("to_string", text).register_fn("to_debug", text);
}

fn register_scale(engine: &mut Engine, context: &Context) {
    let keys: Rc<[u8]> = (0..128).filter(|k| context.scale.contains(context.root, *k)).collect();
    let (scale, root) = (context.scale, context.root);
    engine.register_fn("in_scale", move |key: i64| (0..128).contains(&key) && scale.contains(root, key as u8));
    engine.register_fn("to_scale", move |key: i64| scale.nearest(root, key.clamp(0, 127) as u8) as i64);
    let all = keys.clone();
    engine.register_fn("degree", move |key: i64| all.iter().rposition(|k| *k as i64 <= key).unwrap_or(0) as i64);
    engine.register_fn("scale_key", move |at: i64| keys[at.clamp(0, keys.len() as i64 - 1) as usize] as i64);
}

fn register_chance(engine: &mut Engine, seed: u64) {
    let state = Rc::new(Cell::new(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1));
    let next = move || {
        let mut x = state.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        state.set(x);
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    };
    let (one, two) = (next.clone(), next.clone());
    engine.register_fn("random", next);
    engine.register_fn("random", move |low: i64, high: i64| {
        let span = high.saturating_sub(low).saturating_add(1).max(1);
        low.saturating_add((one() * span as f64) as i64)
    });
    engine.register_fn("random", move |low: f64, high: f64| low + two() * (high - low));
}

fn register_knobs(engine: &mut Engine, chosen: &BTreeMap<String, f64>) -> Rc<RefCell<Vec<Knob>>> {
    let knobs: Rc<RefCell<Vec<Knob>>> = Rc::default();
    let (chosen, list) = (chosen.clone(), knobs.clone());
    let ask = move |name: &str, value: f64, low: f64, high: f64, kind: Kind| {
        let high = high.max(low);
        let value = chosen.get(name).copied().unwrap_or(value).clamp(low, high);
        let mut list = list.borrow_mut();
        if list.len() < MOST_KNOBS && !list.iter().any(|k| k.name == name) {
            list.push(Knob { name: name.into(), value, low, high, kind });
        }
        value
    };
    let (whole, switch) = (ask.clone(), ask.clone());
    engine.register_fn("ask", move |name: &str, value: i64, low: i64, high: i64| {
        whole(name, value as f64, low as f64, high as f64, Kind::Whole).round() as i64
    });
    engine.register_fn("ask", move |name: &str, value: f64, low: f64, high: f64| ask(name, value, low, high, Kind::Real));
    engine.register_fn("ask", move |name: &str, on: bool| switch(name, on as u8 as f64, 0.0, 1.0, Kind::Switch) >= 0.5);
    knobs
}

pub fn run(code: &str, notes: &[Note], context: &Context, chosen: &BTreeMap<String, f64>) -> Outcome {
    let mut engine = Engine::new();
    engine.set_module_resolver(DummyModuleResolver::new());
    engine.set_max_array_size(MOST_NOTES).set_max_string_size(MOST_TEXT * 4).set_max_map_size(MOST_NOTES);
    engine.set_max_call_levels(64).set_max_expr_depths(64, 64);
    let started = Instant::now();
    engine.on_progress(move |count| (count % 512 == 0 && started.elapsed() > LONGEST).then(|| "it took too long".into()));
    let printed: Rc<RefCell<String>> = Rc::default();
    let paper = printed.clone();
    let print = move |text: &str| {
        let mut paper = paper.borrow_mut();
        if paper.len() < MOST_TEXT {
            paper.push_str(text);
            paper.push('\n');
        }
    };
    let debug = print.clone();
    engine.on_print(print).on_debug(move |text, _, _| debug(text));
    register_note(&mut engine);
    register_scale(&mut engine, context);
    register_chance(&mut engine, context.seed);
    let knobs = register_knobs(&mut engine, chosen);
    let mut scope = Scope::new();
    let sizes = [
        ("step", context.grid.max(1)),
        ("beat", TICKS_PER_QUARTER * 4 / context.meter.unit.max(1)),
        ("quarter", TICKS_PER_QUARTER),
        ("bar", context.meter.ticks_per_bar()),
        ("length", context.length),
        ("root", context.root as Tick),
    ];
    for (name, value) in sizes {
        scope.push_constant(name, value as i64);
    }
    scope.push_constant("bpm", context.bpm);
    let list: Array = notes.iter().map(|n| Dynamic::from(Handle::new(*n))).collect();
    scope.push("notes", list);
    let result = engine.run_with_scope(&mut scope, code);
    let error = result.err().map(|e| e.to_string());
    let after: Option<Array> = scope.get_value("notes");
    let mut outcome = Outcome { knobs: knobs.borrow().clone(), printed: printed.borrow().clone(), error, notes: notes.to_vec() };
    if outcome.error.is_some() {
        return outcome;
    }
    let count = after.as_ref().map_or(0, Vec::len);
    let new: Option<Vec<Note>> = after.map(|list| list.into_iter().filter_map(|n| n.try_cast::<Handle>().map(|n| n.0.get())).collect());
    match new.filter(|new| new.len() == count) {
        Some(new) => outcome.notes = new,
        None => outcome.error = Some("\"notes\" must be a list that holds only notes".into()),
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        Context { grid: 240, length: 3840, meter: Meter::new(4, 4), bpm: 120.0, root: 0, scale: Scale::Major, seed: 7 }
    }

    fn with(code: &str, notes: &[Note], values: &[(&str, f64)]) -> Outcome {
        run(code, notes, &context(), &values.iter().map(|v| (v.0.to_string(), v.1)).collect())
    }

    #[test]
    fn the_example_in_the_documentation_works() {
        let text = include_str!("../../../docs/scripts.md");
        let code = text.split("```rhai\n").nth(1).and_then(|rest| rest.split("```").next()).unwrap();
        let notes = [Note::new(0, 240, 60), Note::new(240, 240, 60)];
        let done = with(code, &notes, &[]);
        assert_eq!((done.error, done.notes[0]), (None, notes[0]));
        assert!(done.notes[1].velocity < notes[1].velocity);
    }

    #[test]
    fn a_script_changes_adds_and_removes_notes() {
        let notes = [Note::new(0, 240, 60), Note::new(960, 240, 64)];
        let code = "for n in notes { n.key += 12; n.start += step * 0.5; n.velocity = 1; }
            let low = note(50, beat * 2, bar / 4); low.pan = -0.5; notes.push(low); notes.remove(0); print(notes.len());";
        let done = with(code, &notes, &[]);
        assert_eq!(done.error, None);
        assert_eq!(done.notes, [
            Note { velocity: 1.0, ..Note::new(1080, 240, 76) },
            Note { pan: -0.5, ..Note::new(1920, 960, 50) },
        ]);
        assert_eq!(done.printed, "2\n");
    }

    #[test]
    fn questions_become_knobs() {
        let code = r#"let a = ask("Amount", 3, 1, 8); let b = ask("Level", 0.5, 0.0, 1.0); let c = ask("On", false);
            print(a); print(b); print(c);"#;
        let done = with(code, &[], &[("Amount", 20.0), ("On", 1.0)]);
        assert_eq!((done.printed.as_str(), done.error), ("8\n0.5\ntrue\n", None));
        assert_eq!(done.knobs.iter().map(|k| (k.name.as_str(), k.kind)).collect::<Vec<_>>(), [("Amount", Kind::Whole), ("Level", Kind::Real), ("On", Kind::Switch)]);
    }

    #[test]
    fn mistakes_and_endless_loops_leave_the_notes_alone() {
        let notes = [Note::new(0, 240, 60)];
        let codes = ["notes.clear(); oops();", "notes = [];  loop { }", "notes = [1, 2];", "notes = 5;", "import \"/etc/passwd\" as x;", "let x = ["];
        for code in codes {
            let done = with(code, &notes, &[]);
            assert!(done.error.is_some() && done.notes == notes, "{code}");
        }
    }

    #[test]
    fn the_scale_can_be_walked() {
        let done = with("print(scale_key(degree(60) + 2)); print(to_scale(61)); print(in_scale(61)); print(scale_key(-5)); print(scale_key(500));", &[], &[]);
        assert_eq!(done.printed, "64\n60\nfalse\n0\n127\n", "{:?}", done.error);
    }

    #[test]
    fn every_built_in_script_works() {
        let notes: Vec<Note> = (0..8).map(|i| Note { velocity: 0.5, ..Note::new(i * 240, 240, 60 + i as u8) }).collect();
        let mut counts = BTreeMap::new();
        for (name, code) in BUILT_IN {
            let done = with(code, &notes, &[]);
            assert_eq!(done.error, None, "{name}");
            assert!(!done.knobs.is_empty() && done.notes != notes, "{name}");
            assert!(done.notes.iter().all(|n| n.start < 3840), "{name}");
            counts.insert(name, done.notes.len());
        }
        assert_eq!((counts["Build chords"], counts["Even hits"], counts["Double an octave"], counts["Crescendo"]), (24, 5, 16, 8));
    }
}
