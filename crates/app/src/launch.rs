use std::sync::Arc;

use iced::Task;
use zeststepper_model::{Clip, ClipId, ClipSource, LaneId, Project, Tick};

use crate::app::App;
use crate::message::{LaunchAct, Message, Snap};

const AHEAD: Tick = 3840 * 64;
const MARGIN: f64 = 60.0;
const FIRST_PAD: u8 = 36;
const PADS: usize = 8;
const FIRST_ID: u64 = u64::MAX / 2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Launch {
    pub id: ClipId,
    pub lane: LaneId,
    pub start: Tick,
    pub stop: Option<Tick>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LaunchLook {
    Waiting,
    Playing(f32),
    Stopping(f32),
}

pub struct Launches {
    pub on: bool,
    pub list: Vec<Launch>,
    pub done: Vec<(Clip, Launch)>,
    pub snap: Snap,
    pub keeps: bool,
    pub pads: bool,
    with_song: bool,
    horizon: Tick,
    next_id: u64,
}

impl Default for Launches {
    fn default() -> Self {
        Self {
            on: false,
            list: Vec::new(),
            done: Vec::new(),
            snap: Snap::Bar,
            keeps: false,
            pads: false,
            with_song: false,
            horizon: 0,
            next_id: FIRST_ID,
        }
    }
}

pub fn repeated(project: &Project, clip: &Clip, start: Tick, from: Tick, to: Tick) -> Vec<Clip> {
    let length = clip.length.max(1);
    let is_whole = match clip.source {
        ClipSource::Pattern(id) => {
            let pattern = project.pattern(id).map_or(1, |p| p.length().max(1));
            clip.offset.is_multiple_of(pattern) && length.is_multiple_of(pattern)
        }
        _ => false,
    };
    if to <= start {
        return Vec::new();
    }
    if is_whole {
        return vec![Clip { start, length: to - start, offset: 0, mute: false, ..*clip }];
    }
    let first = from.saturating_sub(start) / length;
    let turns = first.saturating_sub(1)..;
    let starts = turns.map(|turn| start + turn * length).take_while(|at| *at < to);
    starts.map(|at| Clip { start: at, length: length.min(to - at), mute: false, ..*clip }).collect()
}

impl App {
    fn next_launch(&self) -> Tick {
        if !self.is_playing() {
            return 0;
        }
        let now = self.tick() + MARGIN;
        let project = self.project();
        match self.launches.snap {
            Snap::Off => self.tick() as Tick + 1,
            Snap::Bar => project.meter_map().next_bar(now),
            snap => {
                let grid = snap.ticks(project.meter);
                (now / grid as f64).ceil() as Tick * grid
            }
        }
    }

    pub fn launched_project(&mut self) -> Arc<Project> {
        let project = self.history.project();
        let now = self.controller.shared.tick.load() as Tick;
        let horizon = now + AHEAD;
        let mut played = (**project).clone();
        played.tracks.iter_mut().for_each(|t| t.frozen = None);
        let busy: Vec<LaneId> = self.launches.list.iter().map(|l| l.lane).collect();
        let with_song = self.launches.with_song;
        played.clips.retain(|c| with_song && !busy.contains(&c.lane));
        for launch in &self.launches.list {
            let Some(clip) = project.clips.iter().find(|c| c.id == launch.id) else { continue };
            let to = launch.stop.unwrap_or(horizon);
            for part in repeated(project, clip, launch.start, now, to) {
                self.launches.next_id += 1;
                played.clips.push(Clip { id: ClipId(self.launches.next_id), ..part });
            }
            if with_song && let Some(stop) = launch.stop {
                let later = project.clips.iter().filter(|c| c.lane == launch.lane && c.start >= stop);
                played.clips.extend(later.copied());
            }
        }
        if let Some(first) = project.patterns.first() {
            self.launches.next_id += 1;
            let (id, lane) = (ClipId(self.launches.next_id), project.lanes[0].id);
            let source = ClipSource::Pattern(first.id);
            played.clips.push(Clip { id, lane, start: horizon, length: 1, offset: 0, mute: true, source });
        }
        played.loop_region = None;
        played.clips.sort_by_key(|c| c.start);
        self.launches.horizon = horizon;
        Arc::new(played)
    }

    fn begin_launching(&mut self) -> Task<Message> {
        if self.launches.on {
            return Task::none();
        }
        self.launches.with_song = self.song_mode && self.is_playing();
        self.launches.on = true;
        self.launches.list.clear();
        self.launches.done.clear();
        if self.launches.with_song {
            return Task::none();
        }
        let task = if self.is_playing() { self.stop() } else { Task::none() };
        self.launches.on = true;
        self.song_mode = true;
        self.controller.send(zeststepper_engine::engine::Message::Seek(0.0));
        self.controller.shared.tick.store(0.0);
        task
    }

    fn start_clip(&mut self, id: ClipId, at: Tick, toggles: bool) {
        let Some(clip) = self.project().clips.iter().find(|c| c.id == id).copied() else { return };
        let list = &mut self.launches.list;
        let known = list.iter().position(|l| l.id == id && l.stop.is_none_or(|s| s > at));
        if let Some(index) = known {
            if list[index].start >= at && toggles {
                list.remove(index);
            } else if list[index].stop.is_some() {
                list[index].stop = None;
            } else if toggles {
                list[index].stop = Some(at);
            }
            return;
        }
        list.retain(|l| l.lane != clip.lane || l.start < at);
        for launch in list.iter_mut().filter(|l| l.lane == clip.lane && l.stop.is_none_or(|s| s > at)) {
            launch.stop = Some(at);
        }
        list.push(Launch { id, lane: clip.lane, start: at, stop: None });
    }

    pub fn launch_act(&mut self, act: LaunchAct) -> Task<Message> {
        match act {
            LaunchAct::Snap(snap) => self.launches.snap = snap,
            LaunchAct::Keep => self.launches.keeps = !self.launches.keeps,
            LaunchAct::Pads => {
                self.launches.pads = !self.launches.pads;
                self.choose_live();
            }
            LaunchAct::Clip(id) => {
                let task = self.begin_launching();
                let at = self.next_launch();
                self.start_clip(id, at, true);
                return Task::batch([task, self.play_launches()]);
            }
            LaunchAct::Scene(tick) => {
                let here = |c: &&Clip| c.start <= tick && tick < c.end() && !c.mute;
                let ids: Vec<ClipId> = self.project().clips.iter().filter(here).map(|c| c.id).collect();
                if ids.is_empty() {
                    return Task::none();
                }
                let task = self.begin_launching();
                let at = self.next_launch();
                ids.into_iter().for_each(|id| self.start_clip(id, at, false));
                return Task::batch([task, self.play_launches()]);
            }
            LaunchAct::StopLane(lane) => {
                let at = self.next_launch();
                self.launches.list.retain(|l| l.lane != lane || l.start < at);
                for launch in self.launches.list.iter_mut().filter(|l| l.lane == lane && l.stop.is_none()) {
                    launch.stop = Some(at);
                }
                self.sync();
            }
        }
        Task::none()
    }

    fn play_launches(&mut self) -> Task<Message> {
        self.sync();
        if self.is_playing() { Task::none() } else { self.toggle_play() }
    }

    pub fn follow_launches(&mut self) {
        if !self.launches.on {
            return;
        }
        let now = self.tick();
        let over = |l: &Launch| l.stop.is_some_and(|s| (s as f64) < now - 240.0);
        let (over, list): (Vec<_>, Vec<_>) = self.launches.list.iter().partition(|l| over(l));
        self.launches.list = list;
        self.keep_launches(over);
        if self.launches.with_song && self.launches.list.is_empty() {
            self.finish_launches();
            return;
        }
        if now > self.launches.horizon.saturating_sub(AHEAD / 2) as f64 {
            self.sync();
        }
    }

    fn keep_launches(&mut self, over: Vec<Launch>) {
        for launch in over {
            let clip = self.history.project().clips.iter().find(|c| c.id == launch.id).copied();
            self.launches.done.extend(clip.map(|c| (c, launch)));
        }
    }

    pub fn finish_launches(&mut self) {
        if !self.launches.on {
            return;
        }
        let now = self.tick() as Tick;
        let mut list = std::mem::take(&mut self.launches.list);
        list.retain(|l| l.start < now);
        list.iter_mut().for_each(|l| l.stop = Some(l.stop.map_or(now, |s| s.min(now))));
        self.keep_launches(list);
        self.launches.on = false;
        let done = std::mem::take(&mut self.launches.done);
        if self.launches.keeps && !done.is_empty() {
            let name = self.edit("Keep the performance", |p| {
                let parts = |(clip, launch): &(Clip, Launch)| repeated(p, clip, launch.start, 0, launch.stop.unwrap_or(now));
                let clips = done.iter().flat_map(parts).collect();
                p.store_arrangement("Performance", clips)
            });
            self.toast(format!("What you played is in the arrangement {name}"));
        }
        self.sync();
    }

    pub fn press_pad(&mut self, key: u8) -> Option<Message> {
        let pad = key.checked_sub(FIRST_PAD)? as usize;
        let project = self.project();
        let lane = project.lanes.get(pad / PADS)?.id;
        let mut clips: Vec<&Clip> = project.clips.iter().filter(|c| c.lane == lane).collect();
        clips.sort_by_key(|c| c.start);
        let act = clips.get(pad % PADS).map_or(LaunchAct::StopLane(lane), |c| LaunchAct::Clip(c.id));
        Some(Message::Launch(act))
    }

    pub fn choose_live(&mut self) {
        let channel = self.channel.filter(|_| !self.launches.pads);
        self.controller.set_live_channel(channel);
    }

    pub fn launches_alone(&self) -> bool {
        self.launches.on && !self.launches.with_song
    }

    pub fn launch_looks(&self) -> Vec<(ClipId, LaunchLook)> {
        if !self.launches.on {
            return Vec::new();
        }
        let now = self.tick();
        let look = |launch: &Launch| {
            let clip = self.project().clips.iter().find(|c| c.id == launch.id)?;
            let part = ((now - launch.start as f64) / clip.length.max(1) as f64).fract() as f32;
            let look = match launch.stop {
                _ if now < launch.start as f64 => LaunchLook::Waiting,
                Some(stop) if now >= stop as f64 => return None,
                Some(_) => LaunchLook::Stopping(part),
                None => LaunchLook::Playing(part),
            };
            Some((launch.id, look))
        };
        self.launches.list.iter().filter_map(look).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_repeats_until_it_is_stopped() {
        let mut p = Project::starter();
        let (lane, pattern) = (p.lanes[0].id, p.patterns[0].id);
        let id = p.add_clip(lane, 9600, 3840, ClipSource::Pattern(pattern));
        let clip = *p.clips.iter().find(|c| c.id == id).unwrap();
        let whole = repeated(&p, &clip, 3840, 0, 19_200);
        assert_eq!((whole.len(), whole[0].start, whole[0].length), (1, 3840, 15_360));
        let short = Clip { length: 1000, offset: 500, ..clip };
        let parts = repeated(&p, &short, 0, 2500, 4500);
        assert_eq!(parts.iter().map(|c| (c.start, c.length)).collect::<Vec<_>>(), [(1000, 1000), (2000, 1000), (3000, 1000), (4000, 500)]);
        assert!(repeated(&p, &short, 5000, 0, 5000).is_empty());
    }
}
