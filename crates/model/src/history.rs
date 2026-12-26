use std::sync::Arc;

use crate::project::Project;

const DEPTH: usize = 200;

#[derive(Debug, Clone)]
struct Entry {
    label: String,
    project: Arc<Project>,
}

#[derive(Debug)]
pub struct History {
    current: Arc<Project>,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    gesture: Option<String>,
    revision: u64,
    generation: u64,
    saved: u64,
}

impl History {
    pub fn new(project: Project) -> Self {
        Self {
            current: Arc::new(project),
            undo: Vec::new(),
            redo: Vec::new(),
            gesture: None,
            revision: 0,
            generation: 0,
            saved: 0,
        }
    }

    pub fn project(&self) -> &Arc<Project> {
        &self.current
    }

    pub fn edit<R>(&mut self, label: &str, change: impl FnOnce(&mut Project) -> R) -> R {
        self.gesture = None;
        self.apply(label, change).0
    }

    pub fn edit_gesture<R>(&mut self, key: &str, label: &str, change: impl FnOnce(&mut Project) -> R) -> R {
        if self.gesture.as_deref() == Some(key) {
            let result = change(Arc::make_mut(&mut self.current));
            self.revision += 1;
            return result;
        }
        let (result, changed) = self.apply(label, change);
        self.gesture = changed.then(|| key.to_string());
        result
    }

    pub fn end_gesture(&mut self) {
        self.gesture = None;
    }

    pub fn in_gesture(&self) -> bool {
        self.gesture.is_some()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn amend<R>(&mut self, change: impl FnOnce(&mut Project) -> R) -> R {
        self.generation += 1;
        change(Arc::make_mut(&mut self.current))
    }

    fn apply<R>(&mut self, label: &str, change: impl FnOnce(&mut Project) -> R) -> (R, bool) {
        let before = self.current.clone();
        let result = change(Arc::make_mut(&mut self.current));
        let changed = *before != *self.current;
        if changed {
            self.undo.push(Entry { label: label.into(), project: before });
            if self.undo.len() > DEPTH {
                self.undo.remove(0);
            }
            self.redo.clear();
            self.revision += 1;
        }
        (result, changed)
    }

    pub fn undo(&mut self) -> Option<String> {
        self.gesture = None;
        let entry = self.undo.pop()?;
        let project = std::mem::replace(&mut self.current, entry.project);
        self.redo.push(Entry { label: entry.label.clone(), project });
        self.revision += 1;
        Some(entry.label)
    }

    pub fn redo(&mut self) -> Option<String> {
        self.gesture = None;
        let entry = self.redo.pop()?;
        let project = std::mem::replace(&mut self.current, entry.project);
        self.undo.push(Entry { label: entry.label.clone(), project });
        self.revision += 1;
        Some(entry.label)
    }

    pub fn labels(&self) -> (Vec<&str>, Vec<&str>) {
        let undo = self.undo.iter().map(|e| e.label.as_str()).collect();
        (undo, self.redo.iter().rev().map(|e| e.label.as_str()).collect())
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|e| e.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|e| e.label.as_str())
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.revision;
    }

    pub fn mark_saved_at(&mut self, revision: u64) {
        self.saved = revision;
    }

    pub fn is_changed(&self) -> bool {
        self.revision != self.saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gesture_that_starts_without_a_change_can_still_be_undone() {
        let mut history = History::new(Project::empty());
        let start = history.project().bpm;
        history.edit_gesture("tempo", "Tempo", |p| p.bpm = start);
        history.edit_gesture("tempo", "Tempo", |p| p.bpm = 90.0);
        history.edit_gesture("tempo", "Tempo", |p| p.bpm = 91.0);
        assert_eq!(history.undo().as_deref(), Some("Tempo"));
        assert_eq!(history.project().bpm, start);
        assert_eq!(history.undo(), None);
    }

    #[test]
    fn edits_can_be_undone_and_redone() {
        let mut h = History::new(Project::empty());
        h.edit("Tempo", |p| p.bpm = 90.0);
        h.edit("Nothing", |_| ());
        assert_eq!(h.undo_label(), Some("Tempo"));
        assert_eq!(h.undo().as_deref(), Some("Tempo"));
        assert_eq!(h.project().bpm, 120.0);
        assert_eq!(h.redo().as_deref(), Some("Tempo"));
        assert_eq!(h.project().bpm, 90.0);
        assert_eq!(h.redo(), None);
    }

    #[test]
    fn one_drag_is_one_undo_step() {
        let mut h = History::new(Project::empty());
        for bpm in [121.0, 122.0, 123.0] {
            h.edit_gesture("tempo", "Tempo", |p| p.bpm = bpm);
        }
        h.end_gesture();
        h.edit_gesture("tempo", "Tempo", |p| p.bpm = 140.0);
        h.undo();
        assert_eq!(h.project().bpm, 123.0);
        h.undo();
        assert_eq!(h.project().bpm, 120.0);
    }

    #[test]
    fn a_new_edit_drops_the_redo_steps_and_marks_the_project_changed() {
        let mut h = History::new(Project::empty());
        assert!(!h.is_changed());
        h.edit("Tempo", |p| p.bpm = 90.0);
        h.mark_saved();
        assert!(!h.is_changed());
        h.undo();
        assert!(h.is_changed());
        h.edit("Name", |p| p.name = "Song".into());
        assert_eq!(h.redo_label(), None);
    }
}
