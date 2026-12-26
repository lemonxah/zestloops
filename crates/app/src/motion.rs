use std::sync::Arc;
use std::time::{Duration, Instant};

use zestloops_dsp::{ParamSpec, Scale};
use zestloops_engine::PluginOwner;
use zestloops_model::{ClipSource, Device, ParamOwner, ParamTarget, PatternId, Project, Source, Tick};

use crate::app::{App, Learning};
use crate::edit::free_lane;
use crate::message::{Dock, Message, MotionAct};
use crate::params;
use crate::patch_view::target_in;
use crate::settings::MidiLink;

const STILL: Duration = Duration::from_millis(400);
const TAP_GAP: Duration = Duration::from_secs(2);
const TAPS: usize = 8;
const CLOSE: f32 = 0.006;

pub const GLOBALS: &[(&str, &str)] = &[
    ("play", "Play and stop"),
    ("record", "Arm recording"),
    ("metronome", "Metronome"),
    ("tap", "Tap the tempo"),
    ("mode", "Switch between pattern and song"),
    ("next_pattern", "Next pattern"),
    ("last_pattern", "Previous pattern"),
    ("tempo", "Tempo"),
    ("swing", "Swing"),
    ("master", "Volume of the master"),
    ("track_volume", "Volume of the selected mixer track"),
    ("track_pan", "Pan of the selected mixer track"),
    ("channel_volume", "Volume of the selected channel"),
    ("channel_pan", "Pan of the selected channel"),
    ("knob_1", "Knob 1 of the open device"),
    ("knob_2", "Knob 2 of the open device"),
    ("knob_3", "Knob 3 of the open device"),
    ("knob_4", "Knob 4 of the open device"),
    ("knob_5", "Knob 5 of the open device"),
    ("knob_6", "Knob 6 of the open device"),
    ("knob_7", "Knob 7 of the open device"),
    ("knob_8", "Knob 8 of the open device"),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Motion {
    pub target: ParamTarget,
    pub before: f32,
    pub points: Vec<(Tick, f32)>,
}

#[derive(Debug, Default)]
pub struct Motions {
    pub list: Vec<Motion>,
    pub waits: Option<Instant>,
}

pub fn thinned(points: &[(Tick, f32)], unit: &impl Fn(f32) -> f32) -> Vec<(Tick, f32)> {
    let [first, .., last] = points else { return points.to_vec() };
    let line = |tick: Tick| {
        let part = (tick - first.0) as f32 / (last.0 - first.0).max(1) as f32;
        unit(first.1) + (unit(last.1) - unit(first.1)) * part
    };
    let away = |p: &(Tick, f32)| (unit(p.1) - line(p.0)).abs();
    let far = (1..points.len() - 1).max_by(|a, b| away(&points[*a]).total_cmp(&away(&points[*b])));
    match far.filter(|i| away(&points[*i]) > CLOSE) {
        Some(index) => {
            let mut left = thinned(&points[..=index], unit);
            left.pop();
            left.extend(thinned(&points[index..], unit));
            left
        }
        None => vec![*first, *last],
    }
}

fn stepped(points: &[(Tick, f32)]) -> Vec<(Tick, f32)> {
    let mut steps: Vec<(Tick, f32)> = Vec::new();
    for &(tick, value) in points {
        if let Some(last) = steps.last().copied() {
            if last.1 == value {
                continue;
            }
            if tick > last.0 + 1 {
                steps.push((tick - 1, last.1));
            }
        }
        steps.push((tick, value));
    }
    steps
}

fn shaped(points: &[(Tick, f32)], spec: &ParamSpec) -> Vec<(Tick, f32)> {
    match spec.scale {
        Scale::Integer | Scale::Toggle | Scale::Choice(_) => stepped(points),
        _ => thinned(points, &|value| spec.to_unit(value)),
    }
}

pub fn write_motion(project: &mut Project, name: &str, motion: &Motion, points: &[(Tick, f32)]) {
    let (Some(first), Some(last)) = (points.first().map(|p| p.0), points.last().map(|p| p.0)) else { return };
    let known: Vec<_> = project.automations.iter().filter(|a| a.target == motion.target).map(|a| a.id).collect();
    let here = project.clips.iter_mut().find_map(|clip| match clip.source {
        ClipSource::Automation(id) if known.contains(&id) && clip.start <= first && first < clip.end() => {
            clip.length = clip.length.max(last + 1 - clip.start);
            Some((id, clip.start, clip.offset))
        }
        _ => None,
    });
    let (id, start, offset) = here.unwrap_or_else(|| {
        let bar = project.meter.ticks_per_bar();
        let start = first / bar * bar;
        let length = (last + 1 - start).div_ceil(bar) * bar;
        let id = project.add_automation(name, motion.target.clone(), motion.before, length);
        if let Some(automation) = project.automation_mut(id) {
            automation.points.truncate(1);
        }
        let lane = free_lane(project, start, length);
        project.add_clip(lane, start, length, ClipSource::Automation(id));
        (id, start, 0)
    });
    let inside: Vec<_> = points.iter().map(|(tick, value)| (tick - start + offset, *value)).collect();
    if let Some(automation) = project.automation_mut(id) {
        automation.write(&inside);
    }
    params::set(project, &motion.target, motion.before);
}

pub fn write_pattern_motion(project: &mut Project, id: PatternId, name: &str, motion: &Motion, points: &[(Tick, f32)]) {
    let known = project.pattern(id).is_some_and(|p| p.moves.iter().any(|m| m.target == motion.target));
    if !known {
        project.add_move(id, name, motion.target.clone(), motion.before);
    }
    if let Some(moves) = project.pattern_mut(id).and_then(|p| p.moves.iter_mut().find(|m| m.target == motion.target)) {
        Arc::make_mut(moves).write(points);
    }
    params::set(project, &motion.target, motion.before);
}

pub fn tapped_tempo(taps: &[Instant]) -> Option<f32> {
    let [first, .., last] = taps else { return None };
    let seconds = (*last - *first).as_secs_f32() / (taps.len() - 1) as f32;
    (seconds > 0.0).then(|| (600.0 / seconds).round() / 10.0)
}

impl App {
    pub fn is_automated(&self, target: &ParamTarget) -> bool {
        let in_pattern = self.current_pattern().moves.iter().any(|a| a.target == *target);
        in_pattern || self.project().automations.iter().any(|a| a.target == *target)
    }

    pub fn note_motion(&mut self, target: &ParamTarget, before: f32, value: f32) {
        if !(self.record && self.is_playing() && params::can_automate(target)) {
            return;
        }
        let tick = self.tick() as Tick;
        let known = self.motions.list.iter().position(|m| m.target == *target);
        let before = match known {
            Some(at) if self.motions.list[at].points.last().is_some_and(|p| p.0 > tick) => {
                let motion = self.motions.list.remove(at);
                let before = motion.before;
                self.write_motions(vec![motion]);
                before
            }
            _ => before,
        };
        if let Some(motion) = self.motions.list.iter_mut().find(|m| m.target == *target) {
            motion.points.retain(|p| p.0 != tick);
            motion.points.push((tick, value));
            return;
        }
        self.controller.touch(target, true);
        self.motions.list.push(Motion { target: target.clone(), before, points: vec![(tick, value)] });
    }

    fn write_motions(&mut self, motions: Vec<Motion>) {
        for motion in motions {
            let target = motion.target.clone();
            if let Some(param) = params::get(self.project(), &self.controller.plugins, &target) {
                let name = format!("{} {}", params::owner_name(self.project(), &target), param.name);
                let points = shaped(&motion.points, &param.spec);
                let pattern = (!self.song_mode).then_some(self.pattern);
                self.drag_edit(&format!("{target:?}"), "Record automation", |p| match pattern {
                    Some(pattern) => write_pattern_motion(p, pattern, &name, &motion, &points),
                    None => write_motion(p, &name, &motion, &points),
                });
            }
            self.controller.touch(&target, false);
        }
    }

    pub fn finish_motions(&mut self) {
        self.motions.waits = None;
        let motions = std::mem::take(&mut self.motions.list);
        self.write_motions(motions);
        self.history.end_gesture();
    }

    pub fn finish_still_motions(&mut self) {
        if self.motions.waits.is_some_and(|at| at.elapsed() > STILL) {
            self.finish_motions();
        }
    }

    pub fn plugin_moved(&mut self, owner: PluginOwner, index: usize, value: f32) {
        let target = target_in(owner, &index.to_string());
        let ours = self.motions.list.iter().any(|m| m.target == target);
        if ours || !self.is_automated(&target) {
            let before = params::get(self.project(), &self.controller.plugins, &target).map_or(value, |p| p.value);
            self.note_motion(&target, before, value);
            self.motions.waits = Some(Instant::now());
        }
    }

    pub fn motion_act(&mut self, act: MotionAct) {
        match act {
            MotionAct::Add(target) => {
                self.edit("Add modulator", |p| p.add_modulator(target, Source::LFO));
                self.show_page(Dock::Motion);
            }
            MotionAct::Remove(id) => self.edit("Remove modulator", |p| p.modulators.retain(|m| m.id != id)),
            MotionAct::Toggle(id) => {
                self.edit("Switch modulator", |p| p.modulators.iter_mut().find(|m| m.id == id).map(|m| m.on = !m.on));
            }
            MotionAct::Source(id, source) => {
                self.edit("Change modulator", |p| p.modulators.iter_mut().find(|m| m.id == id).map(|m| m.source = source));
            }
            MotionAct::Points(id, points) => {
                let pattern = self.pattern;
                self.drag_edit("moves", "Edit automation", |p| {
                    let moves = p.pattern_mut(pattern).and_then(|p| p.moves.iter_mut().find(|m| m.id == id));
                    match moves {
                        Some(moves) => Arc::make_mut(moves).points = points,
                        None => _ = p.automation_mut(id).map(|a| a.points = points),
                    }
                });
            }
            MotionAct::Done => self.history.end_gesture(),
            MotionAct::Put(goal, target) => self.put(goal, target),
            MotionAct::Form(id, form) => self.use_form(id, form),
            MotionAct::Low(id, unit) => self.use_span(id, Some(unit), None),
            MotionAct::High(id, unit) => self.use_span(id, None, Some(unit)),
            MotionAct::AddMove(target) => {
                self.show_page(Dock::Motion);
                if self.current_pattern().moves.iter().any(|m| m.target == target) {
                    return;
                }
                let Some(param) = params::get(self.project(), &self.controller.plugins, &target) else { return };
                let name = format!("{} {}", params::owner_name(self.project(), &target), param.name);
                let pattern = self.pattern;
                self.edit("Automate", |p| p.add_move(pattern, &name, target, param.value));
            }
            MotionAct::RemoveMove(id) => {
                let pattern = self.pattern;
                self.edit("Remove automation", |p| {
                    if let Some(pattern) = p.pattern_mut(pattern) {
                        pattern.moves.retain(|m| m.id != id);
                    }
                });
            }
        }
    }

    pub fn learn(&mut self, target: ParamTarget) {
        self.learning = Some(Learning::Param(target));
        self.toast("Move a knob or slider on the MIDI keyboard to link it. Press Escape to cancel.");
    }

    pub fn unlink(&mut self, target: &ParamTarget) {
        self.edit("Remove MIDI link", |p| p.controls.retain(|c| c.target != *target));
    }

    pub fn global_target(&self, id: &str) -> Option<ParamTarget> {
        let project = self.project();
        let owner = self.picked_part().or_else(|| self.open_owner());
        let knob = |number: usize| {
            let name = match owner?.device(project)? {
                Device::BuiltIn { kind, .. } => zestloops_dsp::device(kind)?.params.get(number)?.id.to_string(),
                Device::Plugin(_) => number.to_string(),
                Device::Patch(_) => return None,
            };
            Some(target_in(owner?, &name))
        };
        match id {
            "tempo" | "swing" => Some(params::target(ParamOwner::Project, id)),
            "master" => Some(params::track(project.master().id, "volume")),
            "track_volume" => Some(params::track(self.track, "volume")),
            "track_pan" => Some(params::track(self.track, "pan")),
            "channel_volume" => Some(params::channel_mix(self.channel?, "volume")),
            "channel_pan" => Some(params::channel_mix(self.channel?, "pan")),
            _ => knob(id.strip_prefix("knob_")?.parse::<usize>().ok()?.checked_sub(1)?),
        }
    }

    pub fn turn(&mut self, target: ParamTarget, unit: f32) {
        if let Some(param) = params::get(self.project(), &self.controller.plugins, &target) {
            self.set_param(target, param.spec.from_unit(unit), false);
            self.motions.waits = Some(Instant::now());
        }
    }

    fn global_control(&mut self, id: &str, value: u8) -> Option<Message> {
        if let Some(target) = self.global_target(id) {
            self.turn(target, value as f32 / 127.0);
            return None;
        }
        (value > 0).then_some(match id {
            "play" => Message::Play,
            "record" => Message::Record,
            "metronome" => Message::Metronome,
            "tap" => Message::Tap,
            "mode" => Message::SongMode(!self.song_mode),
            "next_pattern" => Message::NextPattern(1),
            "last_pattern" => Message::NextPattern(-1),
            _ => return None,
        })
    }

    pub fn midi_controls(&mut self, controls: Vec<[u8; 3]>) -> Vec<Message> {
        let mut messages = Vec::new();
        for [status, controller, value] in controls {
            let channel = status & 0xf;
            if let Some(Learning::Global(id)) = &self.learning {
                let to = id.to_string();
                self.settings.links.retain(|l| l.to != to && (l.channel, l.controller) != (channel, controller));
                self.settings.links.push(MidiLink { channel, controller, to });
                self.settings_changed();
                self.learning = None;
                continue;
            }
            if let Some(Learning::Param(target)) = self.learning.take() {
                let name = params::get(self.project(), &self.controller.plugins, &target).map(|p| p.name).unwrap_or_default();
                self.edit("Link MIDI control", |p| p.link_control(channel, controller, target));
                self.toast(format!("{name} is linked to MIDI control {controller} on channel {}", channel + 1));
            }
            let links = &self.project().controls;
            let link = links.iter().find(|c| (c.channel, c.controller) == (channel, controller));
            if let Some(target) = link.map(|l| l.target.clone()) {
                self.turn(target, value as f32 / 127.0);
                continue;
            }
            let link = self.settings.links.iter().find(|l| (l.channel, l.controller) == (channel, controller));
            if let Some(id) = link.map(|l| l.to.clone()) {
                messages.extend(self.global_control(&id, value));
            }
        }
        messages
    }

    pub fn tap(&mut self) {
        let now = Instant::now();
        if self.taps.last().is_some_and(|last| now - *last > TAP_GAP) {
            self.taps.clear();
        }
        self.taps.push(now);
        if self.taps.len() > TAPS {
            self.taps.remove(0);
        }
        if let Some(bpm) = tapped_tempo(&self.taps) {
            let tempo = params::target(ParamOwner::Project, "tempo");
            self.set_param(tempo, params::TEMPO.clamp(bpm), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use zestloops_model::Project;

    use super::*;

    #[test]
    fn a_straight_move_needs_two_points_and_a_corner_three() {
        let straight: Vec<_> = (0..100u32).map(|i| (i * 10, i as f32 / 100.0)).collect();
        assert_eq!(thinned(&straight, &|v| v), [(0, 0.0), (990, 0.99)]);
        let corner: Vec<_> = (0..101u32).map(|i| (i * 10, 1.0 - (i as f32 / 50.0 - 1.0).abs())).collect();
        assert_eq!(thinned(&corner, &|v| v), [(0, 0.0), (500, 1.0), (1000, 0.0)]);
        assert_eq!(thinned(&[(5, 0.5)], &|v| v), [(5, 0.5)]);
        assert_eq!(stepped(&[(0, 1.0), (10, 1.0), (20, 2.0)]), [(0, 1.0), (19, 1.0), (20, 2.0)]);
    }

    #[test]
    fn a_motion_makes_a_clip_and_the_next_one_uses_it() {
        let mut project = Project::starter();
        let target = params::track(project.tracks[1].id, "volume");
        let motion = |before| Motion { target: target.clone(), before, points: Vec::new() };
        write_motion(&mut project, "Kick Volume", &motion(1.0), &[(4000, 0.5), (4400, 0.2)]);
        let clip = project.clips[0];
        assert_eq!((clip.start, clip.length, project.automations.len()), (3840, 3840, 1));
        assert_eq!(project.automations[0].value_at(100.0), 1.0);
        assert_eq!(project.automations[0].value_at(560.0), 0.2);
        write_motion(&mut project, "Kick Volume", &motion(1.0), &[(7000, 0.9), (8000, 0.1)]);
        assert_eq!((project.clips.len(), project.automations.len(), project.clips[0].end()), (1, 1, 8001));
        assert_eq!(project.automations[0].value_at(3160.0), 0.9);
        assert_eq!(project.tracks[1].volume, 1.0);
    }

    #[test]
    fn taps_become_a_tempo() {
        let start = Instant::now();
        let taps: Vec<_> = (0..5).map(|i| start + Duration::from_millis(500 * i)).collect();
        assert_eq!(tapped_tempo(&taps), Some(120.0));
        assert_eq!(tapped_tempo(&taps[..1]), None);
    }
}
