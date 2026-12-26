use std::collections::HashSet;

use iced::Task;
use zestloops_engine::engine::Message as Command;
use zestloops_model::{Clip, ClipId, ClipSource, Lane, LaneId, Project};

use crate::app::{App, Focus};
use crate::message::{Dock, Message, Popup, SongAct};

impl App {
    pub fn clip(&self, id: ClipId) -> Option<Clip> {
        self.project().clips.iter().find(|c| c.id == id).copied()
    }

    fn edit_lane(&mut self, label: &str, id: LaneId, change: impl FnOnce(&mut Lane)) {
        self.edit(label, |p| {
            if let Some(lane) = p.lanes.iter_mut().find(|l| l.id == id) {
                change(lane);
            }
        });
    }

    fn selected_clips(&self) -> Vec<Clip> {
        self.project().clips.iter().filter(|c| self.song.selected.contains(&c.id)).copied().collect()
    }

    pub fn song_act(&mut self, act: SongAct) -> Task<Message> {
        if !matches!(act, SongAct::Scroll { .. } | SongAct::Look { .. } | SongAct::ScrollTo(_) | SongAct::ToPlayhead | SongAct::Zoom { .. }) {
            self.focus = Focus::Song;
        }
        match act {
            SongAct::Add { lane, start } => {
                let (source, length) = (self.song.brush, self.brush_length());
                let taken = |c: &Clip| c.lane == lane && c.start == start && c.source == source;
                if !self.project().clips.iter().any(taken) {
                    let id = self.drag_edit("place clips", "Place clip", |p| p.add_clip(lane, start, length, source));
                    self.song.selected = [id].into();
                    if !self.is_playing() {
                        self.set_song_mode(true);
                    }
                }
            }
            SongAct::AddMany { lane, start, count } => {
                let length = self.brush_length();
                for i in 0..count {
                    let _ = self.song_act(SongAct::Add { lane, start: start + i * length });
                }
            }
            SongAct::Change(clips) => self.drag_edit("clips", "Move clips", |p| {
                for new in clips {
                    if let Some(clip) = p.clip_mut(new.id) {
                        *clip = new;
                    }
                }
            }),
            SongAct::Done => self.history.end_gesture(),
            SongAct::Remove(id) => self.drag_edit("erase clips", "Erase clips", |p| p.clips.retain(|c| c.id != id)),
            SongAct::RemoveMany(ids) => {
                self.drag_edit("erase clips", "Erase clips", |p| p.clips.retain(|c| !ids.contains(&c.id)));
            }
            SongAct::Split(id, at) => {
                self.edit("Cut clip", |p| p.split_clip(id, at));
            }
            SongAct::Select(ids) => {
                if let ([id], Some(_)) = (ids.as_slice(), self.sound_clip)
                    && matches!(self.clip(*id).map(|c| c.source), Some(ClipSource::Audio { .. }))
                {
                    self.sound_clip = Some(*id);
                }
                self.song.selected = ids.into_iter().collect();
            }
            SongAct::Pick(id, ids) => {
                let _ = self.song_act(SongAct::Select(ids));
                match self.clip(id).map(|c| c.source) {
                    Some(ClipSource::Pattern(pattern)) if pattern != self.pattern => self.choose_pattern(pattern),
                    Some(source) => self.song.brush = source,
                    None => {}
                }
            }
            SongAct::Scroll { ticks, lanes } => self.look_at_song(self.song.from + ticks, self.song.top + lanes),
            SongAct::Look { from, top } => self.look_at_song(from, top),
            SongAct::ScrollTo(from) => self.look_at_song(from, self.song.top),
            SongAct::ToPlayhead => {
                self.song.follows = true;
                self.song.from = (self.tick() - self.song_seen() * 0.25).max(0.0);
            }
            SongAct::Zoom { factor, tick } => {
                let old = self.song.scale;
                self.song.scale = (old * factor).clamp(0.0008, 0.6);
                let ratio = (old / self.song.scale) as f64;
                self.song.from = (tick - (tick - self.song.from) * ratio).max(0.0);
                self.song.follows &= self.is_playhead_shown();
            }
            SongAct::Seek(tick) => {
                self.song.follows = true;
                self.set_song_mode(true);
                self.play_from = tick;
                self.controller.send(Command::Seek(tick));
                self.controller.shared.tick.store(tick);
            }
            SongAct::Loop(region) => self.drag_edit("loop", "Change loop", |p| p.loop_region = region),
            SongAct::Points(id, points) => self.drag_edit("points", "Edit automation", |p| {
                if let Some(automation) = p.automation_mut(id) {
                    automation.points = points;
                }
            }),
            SongAct::Snap(snap) => self.song.snap = snap,
            SongAct::Tool(tool) => self.song.tool = tool,
            SongAct::Brush(source) => {
                self.song.brush = source;
                if let ClipSource::Pattern(id) = source {
                    self.choose_pattern(id);
                }
            }
            SongAct::MuteLane(id) => {
                self.edit("Mute song track", |p| p.lanes.iter_mut().find(|l| l.id == id).map(|l| l.mute = !l.mute));
            }
            SongAct::Open(id) => {
                let Some(clip) = self.clip(id) else { return Task::none() };
                match clip.source {
                    ClipSource::Pattern(pattern) => {
                        self.choose_pattern(pattern);
                        let shown = self.current_pattern().clone();
                        let written = shown.notes.keys().copied().find(|c| !shown.is_steps_only(*c));
                        match written.or_else(|| shown.notes.keys().copied().next().filter(|_| self.shows(Dock::Notes))) {
                            Some(channel) => return self.update(Message::OpenNotes(channel)),
                            None if !self.shows(Dock::Notes) => self.show_page(Dock::Rack),
                            None => {}
                        }
                    }
                    ClipSource::Audio { .. } => {
                        self.song.brush = clip.source;
                        self.slot = None;
                        self.sound_clip = Some(id);
                        self.show_page(Dock::Device);
                    }
                    source => {
                        self.song.brush = source;
                        self.song.selected = [id].into();
                        self.show_page(Dock::Motion);
                    }
                }
            }
            SongAct::Menu(id, at) => self.clip_popup(id, at),
            SongAct::MarkerMenu(tick, at) => self.open_popup(Popup::Marker(tick), at),
            SongAct::AddMarker => {
                let here = if self.song_mode { self.project().meter_map().nearest_bar(self.tick()) } else { 0 };
                self.edit("Add marker", |p| p.add_marker(here));
            }
            SongAct::RulerMenu(tick, at) => self.open_popup(Popup::Ruler(tick), at),
            SongAct::MarkerAt(tick) => self.edit("Add marker", |p| p.add_marker(tick)),
            SongAct::MeterAt(tick, meter) => {
                self.edit("Change time signature", |p| p.set_meter_at(tick, meter));
                self.send_tempo();
            }
            SongAct::Crossfade => {
                let on = self.edit("Change crossfades", |p| {
                    p.crossfade = !p.crossfade;
                    p.crossfade
                });
                self.toast(if on { "Overlapping audio clips fade into each other" } else { "Overlapping audio clips are added together" });
            }
            SongAct::LockLane(id) => self.edit_lane("Lock song track", id, |l| l.locked = !l.locked),
            SongAct::NestLane(id) => self.edit_lane("Group song tracks", id, |l| l.inside = !l.inside),
            SongAct::FoldLane(id) => self.edit_lane("Fold song tracks", id, |l| l.folded = !l.folded),
            SongAct::MoveLane(id, by) => self.edit("Move song track", |p| p.move_lane(id, by)),
            SongAct::LaneHeight(factor) => self.song.lane_height = (self.song.lane_height * factor).clamp(20.0, 220.0),
            SongAct::AddArrangement(copy) => {
                self.edit("Add arrangement", |p| p.add_arrangement(copy));
            }
            SongAct::Arrangement(name) => {
                let found = self.project().arrangements.iter().position(|a| a.name == name);
                if let Some(index) = found {
                    self.edit("Change arrangement", |p| p.use_arrangement(index));
                }
            }
            SongAct::RemoveArrangement => self.edit("Remove arrangement", Project::remove_arrangement),
            SongAct::RemoveMarker(tick) => self.edit("Remove marker", |p| p.markers.retain(|m| m.tick != tick)),
            SongAct::LaneMenu(id, at) => self.open_popup(Popup::Lane(id), at),
            SongAct::AddMenu(lane, start, at) => self.open_popup(Popup::AddToSong(Some((lane, start))), at),
            SongAct::SelectAll => self.song.selected = self.project().clips.iter().map(|c| c.id).collect(),
            SongAct::Delete => {
                let selected = self.song.selected.clone();
                if !selected.is_empty() {
                    self.edit("Delete clips", |p| p.clips.retain(|c| !selected.contains(&c.id)));
                }
            }
            SongAct::Duplicate => {
                let clips = self.selected_clips();
                let (Some(first), Some(end)) = (clips.iter().map(|c| c.start).min(), clips.iter().map(Clip::end).max()) else {
                    return Task::none();
                };
                let ids = self.edit("Duplicate clips", |p| {
                    let copy = |clip: Clip| p.copy_clip(Clip { start: clip.start + end - first, ..clip });
                    clips.into_iter().map(copy).collect::<Vec<_>>()
                });
                self.song.selected = ids.into_iter().collect();
            }
            SongAct::ToggleMute(id) => {
                let mute = !self.clip(id).is_some_and(|c| c.mute);
                let selected = self.song.selected.clone();
                self.edit("Mute clips", |p| {
                    for clip in p.clips.iter_mut().filter(|c| c.id == id || selected.contains(&c.id)) {
                        clip.mute = mute;
                    }
                });
            }
            SongAct::HearTake(id) => self.edit("Choose a take", |p| p.hear_take(id)),
            SongAct::MakeSelectedUnique => {
                let chosen = self.song.selected.clone();
                self.make_unique(&chosen);
            }
            SongAct::MakeUnique(id) => {
                let chosen = if self.song.selected.contains(&id) { self.song.selected.clone() } else { [id].into() };
                self.make_unique(&chosen);
            }
        }
        Task::none()
    }

    fn make_unique(&mut self, chosen: &HashSet<ClipId>) {
        let clips = self.project().clips.iter().filter(|c| chosen.contains(&c.id));
        let mut patterns: Vec<_> = clips.filter_map(|c| if let ClipSource::Pattern(id) = c.source { Some(id) } else { None }).collect();
        patterns.sort_unstable();
        patterns.dedup();
        if patterns.is_empty() {
            return self.toast("Select a pattern in the song first");
        }
        let new = self.edit("Make unique", |p| {
            let mut last = None;
            for pattern in patterns {
                let Some(new) = p.clone_pattern(pattern) else { continue };
                let old = ClipSource::Pattern(pattern);
                p.clips.iter_mut().filter(|c| c.source == old && chosen.contains(&c.id)).for_each(|c| c.source = ClipSource::Pattern(new));
                last = Some(new);
            }
            last
        });
        if let Some(new) = new {
            self.choose_pattern(new);
        }
    }

    fn look_at_song(&mut self, from: f64, top: f32) {
        let project = self.project();
        let last = project.lanes.iter().filter(|l| project.is_lane_shown(l.id)).count() as f32 - 1.0;
        let from = from.max(0.0);
        self.song.follows &= from == self.song.from;
        self.song.from = from;
        self.song.top = top.clamp(0.0, last.max(0.0));
    }

    pub fn song_seen(&self) -> f64 {
        let side = if self.browser_open { crate::browser::WIDTH } else { 0.0 };
        let width = self.size.width / self.settings.scale - side - crate::song::HEAD;
        (width / self.song.scale) as f64
    }

    fn is_playhead_shown(&self) -> bool {
        let from = self.song.from;
        (from..=from + self.song_seen() * 0.95).contains(&self.tick())
    }

    pub fn follow_playhead(&mut self) {
        let is_shown = self.is_playhead_shown();
        if !self.is_playing() || !self.song_mode || self.launches_alone() {
            self.song.follows = is_shown;
        } else if self.song.follows && !is_shown {
            self.song.from = (self.tick() - self.song_seen() * 0.05).max(0.0);
        }
    }
}
