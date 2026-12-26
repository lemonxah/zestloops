use std::collections::BTreeMap;
use std::sync::Arc;

use crate::edit::color;
use crate::{AutomationId, ClipSource, ParamOwner, Pattern, PatternId, Project};

fn is_plain(name: &str) -> bool {
    name.strip_prefix("Pattern ").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

impl Pattern {
    pub fn is_unused(&self) -> bool {
        self.is_empty() && self.moves.is_empty() && is_plain(&self.name)
    }
}

impl Project {
    fn place_of(&self, id: PatternId) -> Option<usize> {
        self.patterns.iter().position(|p| p.id == id)
    }

    fn renew_moves(&mut self, pattern: &mut Pattern) {
        for moves in &mut pattern.moves {
            Arc::make_mut(moves).id = AutomationId(self.fresh_id());
        }
    }

    pub fn add_pattern(&mut self) -> PatternId {
        let id = PatternId(self.fresh_id());
        let n = self.patterns.len();
        let number = (n + 1..).find(|i| !self.patterns.iter().any(|p| p.name == format!("Pattern {i}")));
        self.patterns.push(Arc::new(Pattern {
            id,
            name: format!("Pattern {}", number.unwrap_or(n + 1)),
            color: color(n),
            steps: 16,
            notes: BTreeMap::new(),
            repeats: BTreeMap::new(),
            moves: Vec::new(),
        }));
        id
    }

    pub fn first_unused_pattern(&self) -> Option<PatternId> {
        self.patterns.iter().find(|p| p.is_unused()).map(|p| p.id)
    }

    pub fn unused_pattern_after(&self, id: PatternId) -> Option<PatternId> {
        let from = self.place_of(id).map_or(0, |at| at + 1);
        self.patterns[from..].iter().find(|p| p.is_unused()).map(|p| p.id)
    }

    pub fn insert_pattern(&mut self, before: PatternId) -> PatternId {
        let at = self.place_of(before);
        let id = self.add_pattern();
        if let (Some(at), Some(new)) = (at, self.patterns.pop()) {
            self.patterns.insert(at, new);
        }
        id
    }

    pub fn move_pattern(&mut self, id: PatternId, by: i32) {
        if let Some(from) = self.place_of(id) {
            let to = (from as i32 + by).clamp(0, self.patterns.len() as i32 - 1) as usize;
            let pattern = self.patterns.remove(from);
            self.patterns.insert(to, pattern);
        }
    }

    pub fn clone_pattern(&mut self, id: PatternId) -> Option<PatternId> {
        let mut copy = Pattern::clone(self.pattern(id)?);
        copy.id = PatternId(self.fresh_id());
        copy.name = format!("{} copy", copy.name);
        copy.color = color(self.patterns.len());
        self.renew_moves(&mut copy);
        let new = copy.id;
        let at = self.place_of(id).map_or(self.patterns.len(), |i| i + 1);
        self.patterns.insert(at, Arc::new(copy));
        Some(new)
    }

    pub fn split_pattern(&mut self, id: PatternId) -> Vec<PatternId> {
        let (Some(at), Some(whole)) = (self.place_of(id), self.pattern(id).cloned()) else { return Vec::new() };
        let is_played = |c: &&crate::Channel| !whole.notes_of(c.id).is_empty();
        let played: Vec<_> = self.channels.iter().filter(is_played).map(|c| (c.id, c.name.clone(), c.color)).collect();
        if played.len() < 2 {
            return Vec::new();
        }
        let mut made = Vec::new();
        for (channel, name, color) in played {
            let is_its = |owner: ParamOwner| matches!(owner, ParamOwner::Channel(c) | ParamOwner::ChannelMix(c) if c == channel);
            let mut part = Pattern {
                id: PatternId(self.fresh_id()),
                name,
                color,
                steps: whole.steps,
                notes: whole.notes.get_key_value(&channel).map(|(c, n)| (*c, n.clone())).into_iter().collect(),
                repeats: whole.repeats.get_key_value(&channel).map(|(c, n)| (*c, *n)).into_iter().collect(),
                moves: whole.moves.iter().filter(|m| is_its(m.target.owner)).cloned().collect(),
            };
            self.renew_moves(&mut part);
            made.push(part.id);
            self.patterns.insert(at + made.len(), Arc::new(part));
        }
        made
    }

    pub fn transpose_pattern(&mut self, id: PatternId, by: i32) {
        let Some(pattern) = self.pattern_mut(id) else { return };
        let played: Vec<_> = pattern.notes.keys().copied().filter(|c| !pattern.is_steps_only(*c)).collect();
        for channel in played {
            for note in pattern.notes.get_mut(&channel).into_iter().flatten() {
                note.key = (note.key as i32 + by).clamp(0, 127) as u8;
            }
        }
    }

    pub fn remove_pattern(&mut self, id: PatternId) {
        self.patterns.retain(|p| p.id != id);
        self.clip_lists().for_each(|clips| clips.retain(|c| c.source != ClipSource::Pattern(id)));
        if self.patterns.is_empty() {
            self.add_pattern();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Note, ParamTarget};

    use super::*;

    fn names(p: &Project) -> Vec<&str> {
        p.patterns.iter().map(|p| p.name.as_str()).collect()
    }

    #[test]
    fn unused_patterns_are_found_in_order() {
        let mut p = Project::starter();
        let first = p.patterns[0].id;
        assert_eq!((p.first_unused_pattern(), p.unused_pattern_after(first)), (Some(first), None));
        let (second, third) = (p.add_pattern(), p.add_pattern());
        assert_eq!(p.unused_pattern_after(first), Some(second));
        p.toggle_step(first, p.channels[0].id, 0, true);
        p.pattern_mut(second).unwrap().name = "Verse".into();
        assert_eq!((p.first_unused_pattern(), p.unused_pattern_after(first)), (Some(third), Some(third)));
    }

    #[test]
    fn patterns_are_inserted_and_moved() {
        let mut p = Project::starter();
        let first = p.patterns[0].id;
        p.insert_pattern(first);
        assert_eq!(names(&p), ["Pattern 2", "Pattern 1"]);
        p.move_pattern(first, -1);
        assert_eq!(names(&p), ["Pattern 1", "Pattern 2"]);
        p.move_pattern(first, -1);
        p.move_pattern(first, 5);
        assert_eq!(names(&p), ["Pattern 2", "Pattern 1"]);
    }

    #[test]
    fn a_pattern_is_split_by_channel() {
        let mut p = Project::starter();
        let (whole, kick, synth) = (p.patterns[0].id, p.channels[0].id, p.channels[4].id);
        p.toggle_step(whole, kick, 0, true);
        assert!(p.split_pattern(whole).is_empty() && p.patterns.len() == 1);
        p.set_notes(whole, synth, vec![Note::new(0, 960, 64)]);
        let target = ParamTarget { owner: ParamOwner::Channel(synth), param: "cutoff".into() };
        let moves = p.add_move(whole, "Cutoff", target, 0.5).unwrap();
        let made = p.split_pattern(whole);
        assert_eq!(names(&p), ["Pattern 1", "Kick", "Synth"]);
        let (first, second) = (p.pattern(made[0]).unwrap(), p.pattern(made[1]).unwrap());
        assert!(first.notes_of(synth).is_empty() && first.notes_of(kick).len() == 1 && first.moves.is_empty());
        assert!(second.notes_of(kick).is_empty() && second.notes_of(synth)[0].key == 64);
        assert!(second.moves.len() == 1 && second.moves[0].id != moves);
    }

    #[test]
    fn a_copy_has_its_own_automation() {
        let mut p = Project::starter();
        let first = p.patterns[0].id;
        let target = ParamTarget { owner: ParamOwner::Project, param: "swing".into() };
        let moves = p.add_move(first, "Swing", target, 0.5).unwrap();
        let copy = p.clone_pattern(first).unwrap();
        assert_ne!(p.pattern(copy).unwrap().moves[0].id, moves);
        assert_eq!(p.pattern(first).unwrap().moves[0].id, moves);
    }

    #[test]
    fn transposing_leaves_plain_steps_alone() {
        let mut p = Project::starter();
        let (pattern, kick, synth) = (p.patterns[0].id, p.channels[0].id, p.channels[4].id);
        p.toggle_step(pattern, kick, 0, true);
        p.set_notes(pattern, synth, vec![Note::new(0, 960, 64), Note::new(0, 960, 120)]);
        p.transpose_pattern(pattern, 12);
        let keys = |channel| p.patterns[0].notes_of(channel).iter().map(|n| n.key).collect::<Vec<_>>();
        assert_eq!((keys(kick), keys(synth)), (vec![60], vec![76, 127]));
    }
}
