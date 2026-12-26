use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use iced::Task;
use zeststepper_dsp::voice::Tune;
use zeststepper_dsp::{Sample, split, trim};
use zeststepper_engine::engine::Message as Command;
use zeststepper_model::{ClipSource, Note, SampleId, TICKS_PER_QUARTER, Tick};

use crate::app::App;
use crate::bounce::write_sample;
use crate::dialogs::Dialog;
use crate::edit::{free_lane, sample_ticks};
use crate::files::blocking;
use crate::message::{EditorAct, Keep, Message, Page};
use crate::samples::Peaks;

const STEPS: usize = 30;
const NEAREST: f64 = 64.0;

#[derive(Clone)]
struct Step {
    sound: Arc<Sample>,
    peaks: Arc<Peaks>,
    tune: Option<Tune>,
}

pub struct Editor {
    pub id: SampleId,
    pub name: String,
    pub sound: Arc<Sample>,
    pub peaks: Arc<Peaks>,
    pub select: (usize, usize),
    pub from: f64,
    pub span: f64,
    pub page: Page,
    pub tune: Option<Tune>,
    pub steady: f32,
    pub gain: f32,
    pub busy: Option<&'static str>,
    pub leaving: bool,
    pub version: u64,
    pub playing: Option<(Instant, usize, usize)>,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

impl Editor {
    fn new(id: SampleId, name: String, sound: Arc<Sample>, peaks: Arc<Peaks>) -> Self {
        Self {
            id,
            name,
            span: sound.len().max(1) as f64,
            sound,
            peaks,
            select: (0, 0),
            from: 0.0,
            page: Page::Wave,
            tune: None,
            steady: 0.0,
            gain: 0.0,
            busy: None,
            leaving: false,
            version: 0,
            playing: None,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    fn now(&self) -> Step {
        Step { sound: self.sound.clone(), peaks: self.peaks.clone(), tune: self.tune.clone() }
    }

    fn become_step(&mut self, step: Step) {
        let shows_all = self.span >= self.sound.len() as f64;
        self.sound = step.sound;
        self.peaks = step.peaks;
        self.tune = step.tune;
        self.version += 1;
        self.leaving = false;
        let length = self.sound.len();
        self.select = (self.select.0.min(length), self.select.1.min(length));
        self.look(self.from, if shows_all { f64::MAX } else { self.span });
    }

    fn put(&mut self, sound: Sample) {
        let old = self.now();
        self.undo.push(old);
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
        let peaks = Arc::new(Peaks::of(&sound));
        self.become_step(Step { sound: Arc::new(sound), peaks, tune: None });
    }

    fn look(&mut self, from: f64, span: f64) {
        let length = self.sound.len().max(1) as f64;
        self.span = span.clamp(NEAREST.min(length), length);
        self.from = from.clamp(0.0, length - self.span);
    }

    pub fn range(&self) -> std::ops::Range<usize> {
        if self.select.1 > self.select.0 { self.select.0..self.select.1 } else { 0..self.sound.len() }
    }

    pub fn has_part(&self) -> bool {
        self.select.1 > self.select.0
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn is_tuned(&self) -> bool {
        self.tune.as_ref().is_some_and(|t| t.is_changed(self.steady))
    }

    pub fn is_changed(&self) -> bool {
        self.can_undo() || self.is_tuned()
    }

    pub fn seconds(&self, frames: usize) -> f64 {
        frames as f64 / self.sound.rate.max(1.0) as f64
    }

    pub fn playhead(&self) -> Option<f64> {
        let (since, from, to) = self.playing?;
        let at = from as f64 + since.elapsed().as_secs_f64() * self.sound.rate as f64;
        (at < to as f64).then_some(at)
    }
}

impl App {
    pub fn close_dialog(&mut self) {
        if matches!(self.dialog, Some(Dialog::Sound)) {
            if let Some(editor) = self.editor.as_mut().filter(|e| e.is_changed() && !e.leaving) {
                editor.leaving = true;
                return;
            }
            self.controller.send(Command::Preview(None));
            self.editor = None;
        }
        self.dialog = None;
    }

    pub fn editor_key(&mut self, chord: &str) -> Task<Message> {
        let Some(editor) = &self.editor else { return Task::none() };
        let act = match chord {
            "Space" if editor.playhead().is_some() => EditorAct::Stop,
            "Space" => EditorAct::Play,
            "Delete" => EditorAct::Change(trim::Change::Delete),
            "Ctrl+A" => EditorAct::Select(0, editor.sound.len()),
            "Ctrl+C" => EditorAct::Copy,
            "Ctrl+X" => EditorAct::Cut,
            "Ctrl+V" => EditorAct::Paste,
            "Ctrl+Z" => EditorAct::Undo,
            "Ctrl+Y" | "Ctrl+Shift+Z" => EditorAct::Redo,
            _ => return Task::none(),
        };
        self.editor_act(act)
    }

    fn open_editor(&mut self, id: SampleId) {
        let name = self.project().sample(id).map(|s| s.name.clone());
        let (Some(name), Some(sound), Some(peaks)) = (name, self.samples.bank.get(&id), self.samples.peaks.get(&id)) else {
            self.error("The sample is not loaded");
            return;
        };
        if sound.font.is_some() {
            self.error("This kind of file cannot be changed here");
            return;
        }
        self.editor = Some(Editor::new(id, name, sound.clone(), peaks.clone()));
        self.dialog = Some(Dialog::Sound);
    }

    pub fn editor_act(&mut self, act: EditorAct) -> Task<Message> {
        if let EditorAct::Open(id) = act {
            self.open_editor(id);
            return Task::none();
        }
        let grid = (self.notes.root, self.notes.note_scale);
        let copied = self.copied_sound.clone();
        let Some(editor) = &mut self.editor else { return Task::none() };
        let is_view = matches!(act, EditorAct::Look(..) | EditorAct::Select(..) | EditorAct::Play | EditorAct::Stop | EditorAct::Played(_) | EditorAct::Gain(_));
        if editor.busy.is_some() && !is_view && !matches!(act, EditorAct::Found(_) | EditorAct::Parted(..) | EditorAct::Kept(..)) {
            return Task::none();
        }
        if !is_view {
            editor.leaving = false;
        }
        match act {
            EditorAct::Open(_) => {}
            EditorAct::Page(page) => {
                editor.page = page;
                if page == Page::Pitch && editor.tune.is_none() {
                    return self.find_tune();
                }
            }
            EditorAct::Look(from, span) => editor.look(from, span),
            EditorAct::Select(a, b) => {
                let length = editor.sound.len();
                editor.select = (a.min(b).min(length), a.max(b).min(length));
            }
            EditorAct::Gain(gain) => editor.gain = gain.clamp(-24.0, 24.0),
            EditorAct::Change(change) => {
                if change == trim::Change::Delete && (!editor.has_part() || editor.range().len() == editor.sound.len()) {
                    return Task::none();
                }
                let range = editor.range();
                let new = trim::change(&editor.sound, range.clone(), change);
                if new.is_empty() {
                    return Task::none();
                }
                editor.put(new);
                match change {
                    trim::Change::Delete => editor.select = (range.start.min(editor.sound.len()), range.start.min(editor.sound.len())),
                    trim::Change::Crop | trim::Change::TrimEnds => {
                        editor.select = (0, 0);
                        editor.look(0.0, f64::MAX);
                    }
                    _ => {}
                }
            }
            EditorAct::Copy | EditorAct::Cut => {
                if editor.has_part() {
                    let part = trim::part(&editor.sound, editor.range());
                    self.copied_sound = Some(Arc::new(part));
                    if act == EditorAct::Cut {
                        return self.editor_act(EditorAct::Change(trim::Change::Delete));
                    }
                }
            }
            EditorAct::Paste => {
                let Some(copied) = copied else { return Task::none() };
                let at = editor.select.0;
                let before = editor.sound.len() - (editor.select.1 - at);
                editor.put(trim::insert(&editor.sound, at..editor.select.1, &copied));
                editor.select = (at, at + editor.sound.len() - before);
            }
            EditorAct::Undo => {
                if let Some(step) = editor.undo.pop() {
                    let now = editor.now();
                    editor.redo.push(now);
                    editor.become_step(step);
                }
            }
            EditorAct::Redo => {
                if let Some(step) = editor.redo.pop() {
                    let now = editor.now();
                    editor.undo.push(now);
                    editor.become_step(step);
                }
            }
            EditorAct::Play => return self.play_part(),
            EditorAct::Played(sound) => {
                let range = editor.range();
                editor.playing = Some((Instant::now(), range.start, range.end));
                self.controller.send(Command::Preview(Some(sound)));
            }
            EditorAct::Stop => {
                editor.playing = None;
                self.controller.send(Command::Preview(None));
            }
            EditorAct::Found(tune) => {
                editor.busy = None;
                editor.version += 1;
                editor.tune = Some(tune);
            }
            EditorAct::Tune(index, wanted) => {
                editor.version += 1;
                if let Some(note) = editor.tune.as_mut().and_then(|t| t.notes.get_mut(index)) {
                    note.wanted = wanted.unwrap_or(note.key).clamp(24.0, 108.0);
                }
            }
            EditorAct::Steady(steady) => {
                editor.version += 1;
                editor.steady = steady.clamp(0.0, 1.0);
            }
            EditorAct::FitScale => {
                editor.version += 1;
                let range = editor.range();
                for note in editor.tune.iter_mut().flat_map(|t| &mut t.notes).filter(|n| n.from < range.end && n.to > range.start) {
                    note.wanted = grid.1.nearest(grid.0, note.key.round().clamp(0.0, 127.0) as u8) as f32;
                }
            }
            EditorAct::Apply => {
                let Some(tune) = editor.tune.clone() else { return Task::none() };
                let (sound, steady) = (editor.sound.clone(), editor.steady);
                editor.busy = Some("Changing the pitch");
                let work = move || tune.render(&sound, steady);
                return Task::perform(blocking(work), |new| Message::Editor(EditorAct::Parted(Arc::new(new))));
            }
            EditorAct::Split(steady) => {
                let sound = editor.sound.clone();
                editor.busy = Some("Splitting");
                let work = move || {
                    let (tonal, sudden) = split::split(&sound);
                    if steady { tonal } else { sudden }
                };
                return Task::perform(blocking(work), |new| Message::Editor(EditorAct::Parted(Arc::new(new))));
            }
            EditorAct::Parted(new) => {
                editor.busy = None;
                editor.steady = 0.0;
                editor.put(Arc::unwrap_or_clone(new));
                if editor.page == Page::Pitch {
                    return self.find_tune();
                }
            }
            EditorAct::WriteNotes => self.write_sung_notes(),
            EditorAct::Keep(keep) => {
                let name = editor.name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end().to_string();
                let (sound, steady) = (editor.sound.clone(), editor.steady);
                let tune = editor.tune.clone().filter(|_| editor.is_tuned());
                editor.busy = Some("Writing the file");
                let folder = self.recordings_folder();
                let work = move || {
                    let sound = tune.map_or(sound.clone(), |t| Arc::new(t.render(&sound, steady)));
                    write_sample(&sound, &folder, &name)
                };
                return Task::perform(blocking(work), move |done| Message::Editor(EditorAct::Kept(keep, done)));
            }
            EditorAct::Kept(keep, Ok(path)) => return self.keep_sound(keep, path),
            EditorAct::Kept(_, Err(problem)) => {
                editor.busy = None;
                self.error(format!("The sound was not written: {problem}"));
            }
        }
        Task::none()
    }

    fn find_tune(&mut self) -> Task<Message> {
        let Some(editor) = &mut self.editor else { return Task::none() };
        editor.busy = Some("Finding the notes");
        let sound = editor.sound.clone();
        Task::perform(blocking(move || Tune::find(&sound)), |tune| Message::Editor(EditorAct::Found(tune)))
    }

    fn play_part(&mut self) -> Task<Message> {
        let Some(editor) = &self.editor else { return Task::none() };
        let (sound, range, steady) = (editor.sound.clone(), editor.range(), editor.steady);
        let tune = editor.tune.clone().filter(|_| editor.is_tuned());
        let work = move || {
            let sound = tune.map_or(sound.clone(), |t| Arc::new(t.render(&sound, steady)));
            Arc::new(trim::part(&sound, range))
        };
        Task::perform(blocking(work), |sound| Message::Editor(EditorAct::Played(sound)))
    }

    fn write_sung_notes(&mut self) {
        let Some(editor) = &self.editor else { return };
        let (Some(tune), Some(channel)) = (&editor.tune, self.channel) else {
            self.error("Choose a channel in the rack first");
            return;
        };
        let range = editor.range();
        let rate = editor.sound.rate as f64;
        let ticks = self.project().bpm / 60.0 * TICKS_PER_QUARTER as f64 / rate;
        let loudest = tune.notes.iter().fold(1e-6f32, |a, n| a.max(n.level));
        let kept = tune.notes.iter().filter(|n| n.from >= range.start && n.from < range.end);
        let notes: Vec<Note> = kept
            .map(|n| {
                let at = |frame: usize| (frame.saturating_sub(range.start) as f64 * ticks).round() as Tick;
                let mut note = Note::new(at(n.from), (at(n.to) - at(n.from)).max(30), n.wanted.round().clamp(0.0, 127.0) as u8);
                note.velocity = (0.35 + 0.65 * n.level / loudest).clamp(0.05, 1.0);
                note
            })
            .collect();
        let (count, pattern) = (notes.len(), self.pattern);
        let name = self.project().channel(channel).map_or(String::new(), |c| c.name.clone());
        self.edit("Write the notes that are heard", |p| p.set_notes(pattern, channel, notes));
        self.toast(format!("Wrote {count} notes for {name}"));
    }

    fn keep_sound(&mut self, keep: Keep, path: PathBuf) -> Task<Message> {
        let Some(editor) = self.editor.take() else { return Task::none() };
        self.controller.send(Command::Preview(None));
        self.dialog = None;
        let seconds = editor.seconds(editor.sound.len());
        match keep {
            Keep::Replace => {
                let new = self.edit("Change the sound", |p| {
                    let new = p.add_sample(path);
                    p.swap_sample(editor.id, new);
                    new
                });
                if let ClipSource::Audio { sample, .. } = &mut self.song.brush
                    && *sample == editor.id
                {
                    *sample = new;
                }
            }
            Keep::Channel => return self.add_sample_channel(path),
            Keep::Song => {
                let clip = self.edit("Add the sound", |p| {
                    let new = p.add_sample(path);
                    let old = p.clips.iter().find(|c| matches!(c.source, ClipSource::Audio { sample, .. } if sample == editor.id)).copied();
                    let length = sample_ticks(seconds, p.bpm);
                    let start = old.map_or(0, |c| c.start);
                    let lane = free_lane(p, start, length);
                    let track = p.master().id;
                    p.add_clip(lane, start, length, ClipSource::audio(new, track))
                });
                self.song.selected = [clip].into();
            }
        }
        self.load_samples(Default::default())
    }
}
