use std::path::PathBuf;
use std::sync::Arc;

use crate::automation::{Automation, ParamOwner, ParamTarget, Point};
use crate::modulator::{Modulator, Source};
use crate::project::*;
use crate::sound::Sound;
use crate::time::{Meter, MeterChange, TICKS_PER_QUARTER, TICKS_PER_STEP, Tick};

pub const COLORS: [u32; 12] = [
    0xf48d11, 0x96dc2e, 0x3987e5, 0xd55181, 0x9085e9, 0x199e70, 0xd95926, 0x5fd6c3, 0xc98500, 0xe66767, 0x8fc3ff,
    0xb9a5fb,
];

pub fn color(index: usize) -> u32 {
    COLORS[index % COLORS.len()]
}

impl Project {
    pub fn empty() -> Self {
        let master = MixerTrack {
            id: TrackId(1),
            name: "Master".into(),
            color: 0x9aa3b2,
            volume: 1.0,
            pan: 0.0,
            width: 1.0,
            mute: false,
            solo: false,
            invert: false,
            takes_in: false,
            gives_out: false,
            armed: false,
            quiet_in: false,
            source: None,
            frozen: None,
            slots: Vec::new(),
            sends: Vec::new(),
        };
        let mut project = Self {
            format_version: FORMAT_VERSION,
            name: "Untitled".into(),
            bpm: 120.0,
            meter: Meter::default(),
            swing: 0.0,
            channels: Vec::new(),
            patterns: Vec::new(),
            tracks: vec![master],
            lanes: Vec::new(),
            clips: Vec::new(),
            automations: Vec::new(),
            samples: Vec::new(),
            loop_region: None,
            markers: Vec::new(),
            controls: Vec::new(),
            meters: Vec::new(),
            arrangements: Vec::new(),
            arrangement: first_arrangement(),
            modulators: Vec::new(),
            crossfade: false,
            bay_session: None,
            next_id: 2,
        };
        for _ in 0..12 {
            project.add_lane();
        }
        project.add_pattern();
        project
    }

    pub fn starter() -> Self {
        let mut project = Self::empty();
        for (name, kind) in [("Kick", 0.0), ("Snare", 1.0), ("Clap", 2.0), ("Hat", 3.0)] {
            let mut device = Device::built_in("drum");
            if let Device::BuiltIn { params, .. } = &mut device {
                params.insert("type".into(), kind);
            }
            let id = project.add_channel(name, device);
            let track = project.add_track(name);
            if let Some(channel) = project.channel_mut(id) {
                channel.track = track;
            }
        }
        let synth = project.add_channel("Synth", Device::built_in("synth"));
        let track = project.add_track("Synth");
        if let Some(channel) = project.channel_mut(synth) {
            channel.track = track;
        }
        project
    }

    pub(crate) fn fresh_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn add_lane(&mut self) -> LaneId {
        let id = LaneId(self.fresh_id());
        let n = self.lanes.len();
        self.lanes.push(Lane { id, name: format!("Track {}", n + 1), color: color(n), mute: false, locked: false, inside: false, folded: false });
        id
    }

    pub fn add_channel(&mut self, name: &str, device: Device) -> ChannelId {
        let id = ChannelId(self.fresh_id());
        let track = self.tracks[0].id;
        let color = color(self.channels.len());
        self.channels.push(Channel { color, ..Channel::new(id, name, device, track) });
        id
    }

    pub fn clone_channel(&mut self, id: ChannelId) -> Option<ChannelId> {
        let mut copy = self.channel(id)?.clone();
        copy.id = ChannelId(self.fresh_id());
        copy.name = format!("{} copy", copy.name);
        let new_id = copy.id;
        let at = self.channels.iter().position(|c| c.id == id).map_or(self.channels.len(), |i| i + 1);
        self.channels.insert(at, copy);
        Some(new_id)
    }

    pub fn remove_channel(&mut self, id: ChannelId) {
        self.channels.retain(|c| c.id != id);
        self.channels.iter_mut().for_each(|c| c.also.retain(|other| *other != id));
        for pattern in &mut self.patterns {
            if pattern.notes.contains_key(&id) || pattern.repeats.contains_key(&id) {
                let pattern = Arc::make_mut(pattern);
                pattern.notes.remove(&id);
                pattern.repeats.remove(&id);
            }
        }
        self.remove_automation_of(|owner| matches!(owner, ParamOwner::Channel(c) | ParamOwner::ChannelMix(c) if *c == id));
    }

    pub fn set_out(&mut self, id: ChannelId, number: u8, track: Option<TrackId>) {
        let Some(channel) = self.channel_mut(id).filter(|_| number > 0) else { return };
        channel.outs.retain(|o| o.number != number);
        channel.outs.extend(track.map(|track| ChannelOut { number, track }));
        channel.outs.sort_by_key(|o| o.number);
    }

    pub fn separate_outs(&mut self, id: ChannelId, count: u8) {
        let Some(channel) = self.channel(id).cloned() else { return };
        for number in (1..count).filter(|number| channel.outs.iter().all(|o| o.number != *number)) {
            let track = self.add_track(&format!("{} {}", channel.name, number + 1));
            if let Some(track) = self.track_mut(track) {
                track.color = channel.color;
            }
            self.set_out(id, number, Some(track));
        }
    }

    pub fn move_channel(&mut self, id: ChannelId, to: usize) {
        if let Some(from) = self.channels.iter().position(|c| c.id == id) {
            let channel = self.channels.remove(from);
            self.channels.insert(to.min(self.channels.len()), channel);
        }
    }

    pub fn add_track(&mut self, name: &str) -> TrackId {
        if self.tracks.len() > MAX_TRACKS {
            return self.tracks[0].id;
        }
        let id = TrackId(self.fresh_id());
        let master = self.tracks[0].id;
        self.tracks.push(MixerTrack {
            id,
            name: name.into(),
            color: color(self.tracks.len() - 1),
            volume: 1.0,
            pan: 0.0,
            width: 1.0,
            mute: false,
            solo: false,
            invert: false,
            takes_in: false,
            gives_out: false,
            armed: false,
            quiet_in: false,
            source: None,
            frozen: None,
            slots: Vec::new(),
            sends: vec![Send::new(master, 1.0)],
        });
        id
    }

    pub fn apply_track(&mut self, id: TrackId, preset: MixerTrack) {
        if self.track(id).is_none() {
            return;
        }
        let old: Vec<SlotId> = self.track(id).map(|t| t.slots.iter().map(|s| s.id).collect()).unwrap_or_default();
        self.remove_automation_of(|owner| matches!(owner, ParamOwner::Slot(s) if old.contains(s)));
        let mut slots = preset.slots;
        slots.truncate(MAX_SLOTS);
        for slot in &mut slots {
            slot.id = SlotId(self.fresh_id());
            slot.sidechain = slot.sidechain.filter(|t| self.track(*t).is_some());
            slot.only_in.retain(|p| self.pattern(*p).is_some());
        }
        if let Some(track) = self.track_mut(id) {
            (track.volume, track.pan, track.width, track.invert) = (preset.volume, preset.pan, preset.width, preset.invert);
            track.slots = slots;
        }
    }

    pub fn clone_track(&mut self, id: TrackId) -> Option<TrackId> {
        let from = self.track(id)?.clone();
        if self.tracks.len() > MAX_TRACKS || id == self.master().id {
            return None;
        }
        let new = self.add_track(&format!("{} copy", from.name));
        self.apply_track(new, from.clone());
        if let Some(track) = self.track_mut(new) {
            (track.color, track.sends) = (from.color, from.sends);
        }
        Some(new)
    }

    pub fn remove_track(&mut self, id: TrackId) {
        let master = self.tracks[0].id;
        if id == master {
            return;
        }
        let slots: Vec<SlotId> = self.track(id).map(|t| t.slots.iter().map(|s| s.id).collect()).unwrap_or_default();
        self.tracks.retain(|t| t.id != id);
        for channel in &mut self.channels {
            if channel.track == id {
                channel.track = master;
            }
            channel.outs.retain(|o| o.track != id);
        }
        for track in &mut self.tracks {
            track.sends.retain(|s| s.to != id);
            for slot in &mut track.slots {
                slot.sidechain = slot.sidechain.filter(|s| *s != id);
            }
        }
        for clip in self.clip_lists().flatten() {
            if let ClipSource::Audio { track, .. } = &mut clip.source
                && *track == id
            {
                *track = master;
            }
        }
        self.remove_automation_of(|owner| match owner {
            ParamOwner::Track(t) => *t == id,
            ParamOwner::Slot(s) => slots.contains(s),
            _ => false,
        });
    }

    pub fn reaches(&self, from: TrackId, to: TrackId) -> bool {
        let mut seen = vec![from];
        let mut next = 0;
        while let Some(&at) = seen.get(next) {
            if at == to {
                return true;
            }
            next += 1;
            let sends = self.track(at).into_iter().flat_map(|t| &t.sends).map(|s| s.to);
            let keys = self
                .tracks
                .iter()
                .filter(|t| t.slots.iter().any(|s| s.sidechain == Some(at)))
                .map(|t| t.id);
            for id in sends.chain(keys) {
                if !seen.contains(&id) {
                    seen.push(id);
                }
            }
        }
        false
    }

    pub fn set_send(&mut self, from: TrackId, to: TrackId, level: Option<f32>) -> bool {
        if from == to || self.track(to).is_none() || (level.is_some() && self.reaches(to, from)) {
            return false;
        }
        let Some(track) = self.track_mut(from) else {
            return false;
        };
        match (track.sends.iter_mut().find(|s| s.to == to), level) {
            (Some(send), Some(level)) => send.level = level,
            (None, Some(level)) => track.sends.push(Send::new(to, level)),
            (_, None) => track.sends.retain(|s| s.to != to),
        }
        true
    }

    pub fn set_sidechain(&mut self, slot: SlotId, from: Option<TrackId>) -> bool {
        let Some(owner) = self.tracks.iter().find(|t| t.slots.iter().any(|s| s.id == slot)).map(|t| t.id) else {
            return false;
        };
        if from.is_some_and(|from| from == owner || self.reaches(owner, from)) {
            return false;
        }
        if let Some(slot) = self.slot_mut(slot) {
            slot.sidechain = from;
        }
        true
    }

    pub fn add_effect(&mut self, track: TrackId, device: Device) -> Option<SlotId> {
        let id = SlotId(self.fresh_id());
        let track = self.track_mut(track)?;
        if track.slots.len() >= MAX_SLOTS {
            return None;
        }
        track.slots.push(EffectSlot::new(id, device));
        Some(id)
    }

    pub fn is_shared(&self, id: TrackId, channel: ChannelId) -> bool {
        let others = self.channels.iter().filter(|c| c.id != channel).any(|c| c.track == id || c.outs.iter().any(|o| o.track == id));
        let is_fed = self.tracks.iter().any(|t| t.sends.iter().any(|s| s.to == id));
        let plays = self.clips.iter().any(|c| matches!(c.source, ClipSource::Audio { track, .. } if track == id));
        id == self.master().id || others || is_fed || plays
    }

    pub fn own_track(&mut self, channel: ChannelId) -> Option<TrackId> {
        let (name, color, old) = self.channel(channel).map(|c| (c.name.clone(), c.color, c.track))?;
        if !self.is_shared(old, channel) {
            return Some(old);
        }
        let new = self.add_track(&name);
        if new == self.master().id {
            return None;
        }
        let track = self.track_mut(new)?;
        (track.color, track.sends) = (color, vec![Send::new(old, 1.0)]);
        self.channel_mut(channel)?.track = new;
        Some(new)
    }

    pub fn remove_effect(&mut self, id: SlotId) {
        for track in &mut self.tracks {
            track.slots.retain(|s| s.id != id);
        }
        self.remove_automation_of(|owner| *owner == ParamOwner::Slot(id));
    }

    pub fn replace_with_insert(&mut self, ids: &[SlotId], goes_to: TrackSource, comes_from: TrackSource) -> Option<SlotId> {
        let is_one = |s: &EffectSlot| ids.contains(&s.id);
        let track = self.tracks.iter().find(|t| t.slots.iter().any(is_one))?;
        let (track, at) = (track.id, track.slots.iter().position(is_one)?);
        ids.iter().for_each(|id| self.remove_effect(*id));
        let id = SlotId(self.fresh_id());
        let ends = (Some(goes_to), Some(comes_from));
        let slot = EffectSlot { goes_to: ends.0, comes_from: ends.1, ..EffectSlot::new(id, Device::built_in("insert")) };
        self.track_mut(track)?.slots.insert(at, slot);
        Some(id)
    }

    pub fn move_effect(&mut self, id: SlotId, by: i32) {
        for track in &mut self.tracks {
            if let Some(from) = track.slots.iter().position(|s| s.id == id) {
                let to = (from as i32 + by).clamp(0, track.slots.len() as i32 - 1) as usize;
                let slot = track.slots.remove(from);
                track.slots.insert(to, slot);
                return;
            }
        }
    }

    pub fn add_sample(&mut self, path: PathBuf) -> SampleId {
        if let Some(known) = self.samples.iter().find(|s| s.path == path) {
            return known.id;
        }
        let id = SampleId(self.fresh_id());
        let name = path.file_stem().map_or_else(|| "Sample".into(), |n| n.to_string_lossy().into_owned());
        self.samples.push(SampleRef { id, name, path, embedded: None });
        id
    }

    pub fn swap_sample(&mut self, old: SampleId, new: SampleId) {
        let swap = |device: &mut Device| device.swap_samples(|id| Some(if id == old { new } else { id }));
        let slots = self.tracks.iter_mut().flat_map(|t| &mut t.slots).map(|s| &mut s.device);
        self.channels.iter_mut().map(|c| &mut c.device).chain(slots).for_each(swap);
        for clip in self.clips.iter_mut().chain(self.arrangements.iter_mut().flat_map(|a| &mut a.clips)) {
            if let ClipSource::Audio { sample, .. } = &mut clip.source
                && *sample == old
            {
                *sample = new;
            }
        }
        self.tracks.iter_mut().filter(|t| t.frozen == Some(old)).for_each(|t| t.frozen = Some(new));
    }

    pub fn used_samples(&self) -> Vec<SampleId> {
        let mut used: Vec<SampleId> = self
            .channels
            .iter()
            .map(|c| &c.device)
            .chain(self.tracks.iter().flat_map(|t| &t.slots).map(|s| &s.device))
            .flat_map(Device::samples)
            .chain(self.tracks.iter().filter_map(|t| t.frozen))
            .chain(self.clips.iter().chain(self.arrangements.iter().flat_map(|a| &a.clips)).filter_map(|c| match c.source {
                ClipSource::Audio { sample, .. } => Some(sample),
                _ => None,
            }))
            .collect();
        used.sort_unstable();
        used.dedup();
        used
    }

    pub fn toggle_step(&mut self, pattern: PatternId, channel: ChannelId, step: usize, on: bool) {
        let Some(pattern) = self.pattern_mut(pattern) else { return };
        let notes = pattern.notes.entry(channel).or_default();
        let present = notes.iter().any(|n| n.step_index() == step);
        if on && !present {
            notes.push(Note::step(step));
            notes.sort_by_key(|n| n.start);
        } else if !on {
            notes.retain(|n| n.step_index() != step);
        }
        pattern.notes.retain(|_, notes| !notes.is_empty());
    }

    pub fn set_repeat(&mut self, pattern: PatternId, channel: ChannelId, steps: Option<usize>) {
        let Some(pattern) = self.pattern_mut(pattern) else { return };
        match steps.filter(|s| *s < pattern.steps) {
            Some(steps) => _ = pattern.repeats.insert(channel, steps.max(1)),
            None => _ = pattern.repeats.remove(&channel),
        }
    }

    pub fn set_steps(&mut self, pattern: PatternId, steps: usize) {
        if let Some(pattern) = self.pattern_mut(pattern) {
            pattern.steps = steps.clamp(1, MAX_STEPS);
        }
    }

    pub fn set_notes(&mut self, pattern: PatternId, channel: ChannelId, mut notes: Vec<Note>) {
        let Some(pattern) = self.pattern_mut(pattern) else { return };
        notes.sort_by_key(|n| (n.start, n.key));
        if notes.is_empty() {
            pattern.notes.remove(&channel);
        } else {
            pattern.notes.insert(channel, notes);
        }
        let bar = 16;
        let needed = pattern.last_step();
        if needed > pattern.steps {
            pattern.steps = needed.div_ceil(bar).saturating_mul(bar).min(MAX_STEPS);
        }
    }

    pub fn add_clip(&mut self, lane: LaneId, start: Tick, length: Tick, source: ClipSource) -> ClipId {
        let id = ClipId(self.fresh_id());
        self.clips.push(Clip { id, lane, start, length: length.max(1), offset: 0, mute: false, source });
        id
    }

    pub fn copy_clip(&mut self, clip: Clip) -> ClipId {
        let id = ClipId(self.fresh_id());
        self.clips.push(Clip { id, ..clip });
        id
    }

    pub fn clip_length(&self, source: ClipSource) -> Tick {
        match source {
            ClipSource::Pattern(id) => self.pattern(id).map_or(TICKS_PER_STEP, |p| p.length()),
            ClipSource::Automation(id) => self.automation(id).map_or(TICKS_PER_STEP, |a| a.length().max(TICKS_PER_STEP)),
            ClipSource::Audio { .. } => self.meter.ticks_per_bar(),
        }
    }

    pub fn split_clip(&mut self, id: ClipId, at: Tick) -> Option<ClipId> {
        let clip = self.clip_mut(id)?;
        if at <= clip.start || at >= clip.end() {
            return None;
        }
        let left = at - clip.start;
        let mut right = *clip;
        if let ClipSource::Audio { sound, .. } = &mut right.source {
            sound.fade_in = 0;
        }
        if let ClipSource::Audio { sound, .. } = &mut clip.source {
            sound.fade_out = 0;
        }
        clip.length = left;
        right.start = at;
        right.length -= left;
        right.offset += left;
        Some(self.copy_clip(right))
    }

    pub fn add_takes(&mut self, lane: LaneId, track: TrackId, takes: &[(SampleId, Tick, Tick)]) -> Option<ClipId> {
        let (&(sample, start, length), older) = takes.split_last()?;
        for &(sample, start, length) in older {
            let below = self.lane_below(lane, start, start + length);
            let id = self.add_clip(below, start, length, ClipSource::audio(sample, track));
            if let Some(clip) = self.clip_mut(id) {
                clip.mute = true;
            }
        }
        Some(self.add_clip(lane, start, length, ClipSource::audio(sample, track)))
    }

    pub fn add_parts(&mut self, id: ClipId, parts: &[(SampleId, &str)]) -> Vec<ClipId> {
        let Some(clip) = self.clips.iter().find(|c| c.id == id).copied() else { return Vec::new() };
        let at = self.lanes.iter().position(|l| l.id == clip.lane).unwrap_or(0);
        let count = self.lanes.iter().skip(at + 1).take_while(|l| l.inside).count();
        let mut made = Vec::new();
        for (number, (part, name)) in parts.iter().enumerate() {
            let lane = self.add_lane();
            if let Some(mut new) = self.lanes.pop() {
                (new.name, new.color, new.inside) = (name.to_string(), self.lanes[at].color, true);
                self.lanes.insert(at + count + number + 1, new);
            }
            let mut copy = clip;
            (copy.id, copy.lane, copy.mute) = (ClipId(self.fresh_id()), lane, false);
            if let ClipSource::Audio { sample, .. } = &mut copy.source {
                *sample = *part;
            }
            made.push(copy.id);
            self.clips.push(copy);
        }
        if let Some(clip) = self.clip_mut(id) {
            clip.mute = true;
        }
        made
    }

    fn lane_below(&mut self, lane: LaneId, start: Tick, end: Tick) -> LaneId {
        let at = self.lanes.iter().position(|l| l.id == lane).unwrap_or(0);
        let count = self.lanes.iter().skip(at + 1).take_while(|l| l.inside).count();
        let is_free = |lane: &&Lane| !self.clips.iter().any(|c| c.lane == lane.id && c.start < end && start < c.end());
        if let Some(free) = self.lanes[at + 1..=at + count].iter().find(is_free) {
            return free.id;
        }
        let id = self.add_lane();
        if let Some(mut new) = self.lanes.pop() {
            (new.name, new.color, new.inside) = (format!("Take {}", count + 1), self.lanes[at].color, true);
            self.lanes.insert(at + count + 1, new);
        }
        id
    }

    pub fn hear_take(&mut self, id: ClipId) {
        let Some((start, end)) = self.clip_mut(id).map(|c| (c.start, c.end())) else { return };
        for other in self.takes_beside(id) {
            if self.clip_mut(other).is_some_and(|c| c.mute) {
                continue;
            }
            let middle = self.split_clip(other, start).unwrap_or(other);
            self.split_clip(middle, end);
            if let Some(clip) = self.clip_mut(middle) {
                clip.mute = true;
            }
        }
        if let Some(clip) = self.clip_mut(id) {
            clip.mute = false;
        }
    }

    pub fn add_automation(&mut self, name: &str, target: ParamTarget, value: f32, length: Tick) -> AutomationId {
        let id = AutomationId(self.fresh_id());
        let point = |tick| Point { tick, value, curve: Default::default() };
        self.automations.push(Arc::new(Automation {
            id,
            name: name.into(),
            color: color(self.automations.len() + 4),
            target,
            points: vec![point(0), point(length.max(TICKS_PER_STEP))],
        }));
        id
    }

    pub fn remove_automation(&mut self, id: AutomationId) {
        self.automations.retain(|a| a.id != id);
        self.clip_lists().for_each(|clips| clips.retain(|c| c.source != ClipSource::Automation(id)));
    }

    pub(crate) fn clip_lists(&mut self) -> impl Iterator<Item = &mut Vec<Clip>> {
        std::iter::once(&mut self.clips).chain(self.arrangements.iter_mut().map(|a| &mut a.clips))
    }

    fn remove_automation_of(&mut self, owner: impl Fn(&ParamOwner) -> bool) {
        self.remove_automation_on(|target| owner(&target.owner));
    }

    fn remove_automation_on(&mut self, gone: impl Fn(&ParamTarget) -> bool) {
        let automations: Vec<AutomationId> = self.automations.iter().filter(|a| gone(&a.target)).map(|a| a.id).collect();
        for id in automations {
            self.remove_automation(id);
        }
        self.controls.retain(|c| !gone(&c.target));
        self.modulators.retain(|m| !gone(&m.target));
        for pattern in &mut self.patterns {
            if pattern.moves.iter().any(|m| gone(&m.target)) {
                Arc::make_mut(pattern).moves.retain(|m| !gone(&m.target));
            }
        }
    }

    pub fn remove_part(&mut self, owner: ParamOwner, part: u32) {
        let device = match owner {
            ParamOwner::Channel(id) => self.channel_mut(id).map(|c| &mut c.device),
            ParamOwner::Slot(id) => self.slot_mut(id).map(|s| &mut s.device),
            _ => None,
        };
        if let Some(Device::Patch(patch)) = device {
            patch.remove(part);
            self.remove_automation_on(|t| t.owner == owner && crate::patch::split_param(&t.param).is_some_and(|p| p.0 == part));
        }
    }

    pub fn remove_lane(&mut self, id: LaneId) {
        self.lanes.retain(|l| l.id != id);
        self.clip_lists().for_each(|clips| clips.retain(|c| c.lane != id));
        if let Some(first) = self.lanes.first_mut() {
            first.inside = false;
        }
    }

    pub fn add_move(&mut self, pattern: PatternId, name: &str, target: ParamTarget, value: f32) -> Option<AutomationId> {
        let length = self.pattern(pattern)?.length();
        self.add_automation(name, target, value, length);
        let made = self.automations.pop()?;
        let id = made.id;
        self.pattern_mut(pattern)?.moves.push(made);
        Some(id)
    }

    pub fn move_lane(&mut self, id: LaneId, by: i32) {
        if let Some(from) = self.lanes.iter().position(|l| l.id == id) {
            let to = (from as i32 + by).clamp(0, self.lanes.len() as i32 - 1) as usize;
            let lane = self.lanes.remove(from);
            self.lanes.insert(to, lane);
            self.lanes[0].inside = false;
        }
    }

    pub fn add_arrangement(&mut self, copy: bool) {
        let used = |name: &str| self.arrangement == name || self.arrangements.iter().any(|a| a.name == name);
        let name = (1..).map(|i| format!("Arrangement {i}")).find(|name| !used(name)).unwrap_or_default();
        let now = if copy { self.arrangement_now() } else { Arrangement { name: String::new(), clips: Vec::new(), loop_region: None, markers: Vec::new(), meters: Vec::new() } };
        let mut new = Arrangement { name, ..now };
        for clip in &mut new.clips {
            clip.id = ClipId(self.next_id);
            self.next_id += 1;
        }
        self.arrangements.push(new);
        self.use_arrangement(self.arrangements.len() - 1);
    }

    pub fn store_arrangement(&mut self, prefix: &str, clips: Vec<Clip>) -> String {
        let used = |name: &str| self.arrangement == name || self.arrangements.iter().any(|a| a.name == name);
        let name = (1..).map(|i| format!("{prefix} {i}")).find(|name| !used(name)).unwrap_or_default();
        let clips = clips.into_iter().map(|clip| Clip { id: ClipId(self.fresh_id()), ..clip }).collect();
        let meters = self.meters.clone();
        self.arrangements.push(Arrangement { name: name.clone(), clips, loop_region: None, markers: Vec::new(), meters });
        name
    }

    fn arrangement_now(&self) -> Arrangement {
        Arrangement {
            name: self.arrangement.clone(),
            clips: self.clips.clone(),
            loop_region: self.loop_region,
            markers: self.markers.clone(),
            meters: self.meters.clone(),
        }
    }

    pub fn use_arrangement(&mut self, index: usize) {
        if index >= self.arrangements.len() {
            return;
        }
        let now = self.arrangement_now();
        let new = std::mem::replace(&mut self.arrangements[index], now);
        (self.arrangement, self.clips) = (new.name, new.clips);
        (self.loop_region, self.markers, self.meters) = (new.loop_region, new.markers, new.meters);
        self.arrangements.sort_by(|a, b| a.name.cmp(&b.name));
    }

    pub fn remove_arrangement(&mut self) {
        if let Some(next) = self.arrangements.len().checked_sub(1) {
            let gone = self.arrangement.clone();
            self.use_arrangement(next);
            self.arrangements.retain(|a| a.name != gone);
        }
    }

    pub fn set_meter_at(&mut self, tick: Tick, meter: Option<Meter>) {
        let at = self.meter_map().nearest_bar(tick as f64);
        if at == 0 {
            self.meter = meter.unwrap_or(self.meter);
            return;
        }
        self.meters.retain(|m| m.tick != at);
        self.meters.extend(meter.map(|meter| MeterChange { tick: at, meter }));
        self.meters.sort_by_key(|m| m.tick);
    }

    pub fn add_modulator(&mut self, target: ParamTarget, source: Source) -> ModulatorId {
        let id = ModulatorId(self.fresh_id());
        self.modulators.push(Modulator { id, target, source, depth: 0.25, on: true });
        id
    }

    pub fn euclid(&mut self, pattern: PatternId, channel: ChannelId, hits: usize) {
        let Some(steps) = self.pattern(pattern).map(|p| p.steps) else { return };
        let on = |step: usize| (step * hits) % steps.max(1) < hits;
        let notes = (0..steps).filter(|s| hits > 0 && on(*s)).map(Note::step).collect();
        self.set_notes(pattern, channel, notes);
    }

    pub fn random_steps(&mut self, pattern: PatternId, channel: ChannelId, amount: f32, seed: u64) {
        let Some(steps) = self.pattern(pattern).map(|p| p.steps) else { return };
        let mut state = seed | 1;
        let mut dice = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32
        };
        let mut notes = Vec::new();
        for step in 0..steps {
            let (chosen, loud) = (dice() < amount, dice());
            if chosen {
                notes.push(Note { velocity: 0.45 + loud * 0.55, ..Note::step(step) });
            }
        }
        self.set_notes(pattern, channel, notes);
    }

    pub fn add_marker(&mut self, tick: Tick) {
        if self.markers.iter().any(|m| m.tick == tick) {
            return;
        }
        let number = (1..).find(|i| !self.markers.iter().any(|m| m.name == format!("Part {i}")));
        self.markers.push(Marker { tick, name: format!("Part {}", number.unwrap_or(1)) });
        self.markers.sort_by_key(|m| m.tick);
    }

    pub fn link_control(&mut self, channel: u8, controller: u8, target: ParamTarget) {
        self.controls.retain(|c| c.target != target && (c.channel, c.controller) != (channel, controller));
        self.controls.push(ControlLink { channel, controller, target });
    }

    pub fn fit_clip(&mut self, id: ClipId, seconds: f64, change: impl FnOnce(&mut f32, &mut Sound)) {
        let bpm = self.bpm;
        let Some(clip) = self.clip_mut(id) else { return };
        let ClipSource::Audio { gain, sound, .. } = &mut clip.source else { return };
        let natural = |time: f64| (seconds / time * bpm / 60.0 * TICKS_PER_QUARTER as f64).round().max(1.0) as Tick;
        let old = sound.playback(seconds, bpm).time;
        change(gain, sound);
        let new = sound.playback(seconds, bpm).time;
        if seconds <= 0.0 || (new / old - 1.0).abs() < 1e-9 {
            return;
        }
        if clip.offset == 0 && clip.length.abs_diff(natural(old)) <= 2 {
            clip.length = natural(new);
        } else {
            let scaled = |ticks: Tick| (ticks as f64 * old / new).round() as Tick;
            clip.length = scaled(clip.length).max(1);
            clip.offset = scaled(clip.offset);
        }
    }

    pub fn repair(&mut self) {
        if self.tracks.is_empty() {
            self.tracks = Self::empty().tracks;
        }
        let master = self.tracks[0].id;
        self.tracks[0].sends.clear();
        let tracks: Vec<TrackId> = self.tracks.iter().map(|t| t.id).collect();
        let slots = self.tracks.iter_mut().flat_map(|t| &mut t.slots).map(|s| &mut s.device);
        for device in self.channels.iter_mut().map(|c| &mut c.device).chain(slots) {
            if let Device::Patch(patch) = device {
                patch.repair();
            }
        }
        for channel in &mut self.channels {
            if !tracks.contains(&channel.track) {
                channel.track = master;
            }
            channel.outs.retain(|o| o.number > 0 && tracks.contains(&o.track));
        }
        let patterns: Vec<PatternId> = self.patterns.iter().map(|p| p.id).collect();
        for slot in self.tracks.iter_mut().flat_map(|t| &mut t.slots) {
            slot.keep_patterns(|id| patterns.contains(&id));
        }
        for track in &mut self.tracks {
            let own = track.id;
            track.sends.retain(|s| s.to != own && tracks.contains(&s.to));
            track.slots.truncate(MAX_SLOTS);
        }
        let ids: Vec<TrackId> = tracks.clone();
        for id in ids {
            let sends = self.track(id).map(|t| t.sends.clone()).unwrap_or_default();
            for send in sends {
                if self.reaches(send.to, id)
                    && let Some(track) = self.track_mut(id)
                {
                    track.sends.retain(|s| s.to != send.to);
                }
            }
        }
        if self.patterns.is_empty() {
            self.add_pattern();
        }
        if self.lanes.is_empty() {
            self.add_lane();
        }
        let lanes: Vec<LaneId> = self.lanes.iter().map(|l| l.id).collect();
        self.clip_lists().for_each(|clips| clips.retain(|c| lanes.contains(&c.lane) && c.length > 0));
        self.meters.retain(|m| m.tick > 0);
        self.meters.sort_by_key(|m| m.tick);
        self.meters.iter_mut().for_each(|m| m.meter = Meter::new(m.meter.beats, m.meter.unit));
        self.bpm = self.bpm.clamp(crate::time::MIN_BPM, crate::time::MAX_BPM);
        self.meter = Meter::new(self.meter.beats, self.meter.unit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_notes_and_can_be_switched_off_again() {
        let mut p = Project::starter();
        let (pattern, channel) = (p.patterns[0].id, p.channels[0].id);
        p.toggle_step(pattern, channel, 4, true);
        p.toggle_step(pattern, channel, 0, true);
        p.toggle_step(pattern, channel, 0, true);
        let notes = p.patterns[0].notes_of(channel);
        assert_eq!(notes.iter().map(Note::step_index).collect::<Vec<_>>(), [0, 4]);
        assert!(p.patterns[0].is_steps_only(channel));
        p.toggle_step(pattern, channel, 0, false);
        p.toggle_step(pattern, channel, 4, false);
        assert!(p.patterns[0].is_empty() && p.patterns[0].notes.is_empty());
    }

    #[test]
    fn a_pattern_grows_in_whole_bars_when_notes_need_it() {
        let mut p = Project::starter();
        let (pattern, channel) = (p.patterns[0].id, p.channels[4].id);
        p.set_notes(pattern, channel, vec![Note::new(TICKS_PER_STEP * 15, TICKS_PER_STEP * 2, 64)]);
        assert_eq!(p.patterns[0].steps, 32);
        p.set_steps(pattern, 9999);
        assert_eq!(p.patterns[0].steps, MAX_STEPS);
    }

    #[test]
    fn removing_a_channel_takes_its_notes_and_automation() {
        let mut p = Project::starter();
        let (pattern, channel, lane) = (p.patterns[0].id, p.channels[0].id, p.lanes[0].id);
        p.toggle_step(pattern, channel, 0, true);
        let target = ParamTarget { owner: ParamOwner::Channel(channel), param: "tune".into() };
        let automation = p.add_automation("Tune", target, 0.5, 960);
        p.add_clip(lane, 0, 960, ClipSource::Automation(automation));
        p.remove_channel(channel);
        assert!(p.channel(channel).is_none() && p.patterns[0].is_empty());
        assert!(p.automations.is_empty() && p.clips.is_empty());
    }

    #[test]
    fn mixer_routes_cannot_loop() {
        let mut p = Project::empty();
        let (a, b, c) = (p.add_track("A"), p.add_track("B"), p.add_track("C"));
        assert!(p.set_send(a, b, Some(1.0)));
        assert!(p.set_send(b, c, Some(0.5)));
        assert!(!p.set_send(c, a, Some(1.0)));
        assert!(!p.set_send(a, a, Some(1.0)));
        let slot = p.add_effect(a, Device::built_in("compressor")).unwrap();
        assert!(!p.set_sidechain(slot, Some(c)));
        let on_c = p.add_effect(c, Device::built_in("compressor")).unwrap();
        assert!(p.set_sidechain(on_c, Some(a)));
        p.remove_track(b);
        assert_eq!(p.track(a).unwrap().sends.len(), 1);
    }

    #[test]
    fn a_removed_track_hands_its_channels_to_the_master() {
        let mut p = Project::starter();
        let (channel, track) = (p.channels[0].id, p.channels[0].track);
        p.remove_track(track);
        assert_eq!(p.channel(channel).unwrap().track, p.master().id);
        let master = p.master().id;
        p.remove_track(master);
        assert_eq!(p.master().id, master);
    }

    #[test]
    fn splitting_a_clip_keeps_what_it_plays() {
        let mut p = Project::empty();
        let source = ClipSource::Pattern(p.patterns[0].id);
        let id = p.add_clip(p.lanes[0].id, 1000, 3000, source);
        assert_eq!(p.split_clip(id, 1000), None);
        let right = p.split_clip(id, 2500).unwrap();
        let right = *p.clip_mut(right).unwrap();
        assert_eq!((right.start, right.length, right.offset), (2500, 1500, 1500));
        assert_eq!(p.clip_mut(id).unwrap().length, 1500);
    }

    #[test]
    fn an_audio_clip_gets_longer_when_it_is_slower() {
        let mut p = Project::empty();
        let (sample, master, lane) = (p.add_sample("/tmp/loop.wav".into()), p.master().id, p.lanes[0].id);
        let id = p.add_clip(lane, 0, 3840, ClipSource::audio(sample, master));
        p.fit_clip(id, 2.0, |_, s| s.speed = 0.5);
        assert_eq!(p.clip_mut(id).unwrap().length, 7680);
        p.fit_clip(id, 2.0, |_, s| s.beats = 3);
        assert_eq!(p.clip_mut(id).unwrap().length, 2880);
        let right = p.split_clip(id, 960).unwrap();
        p.fit_clip(right, 2.0, |_, s| s.beats = 6);
        let right = *p.clip_mut(right).unwrap();
        assert_eq!((right.offset, right.length), (1920, 3840));
        p.fit_clip(id, 2.0, |gain, s| (*gain, s.pitch) = (0.5, 7.0));
        assert_eq!(p.clip_mut(id).unwrap().length, 960);
    }

    #[test]
    fn markers_and_controls_are_not_doubled() {
        let mut p = Project::starter();
        for tick in [3840, 0, 3840] {
            p.add_marker(tick);
        }
        assert_eq!(p.markers.iter().map(|m| (m.tick, m.name.as_str())).collect::<Vec<_>>(), [(0, "Part 2"), (3840, "Part 1")]);
        let target = |track: TrackId, param: &str| ParamTarget { owner: ParamOwner::Track(track), param: param.into() };
        let track = p.tracks[1].id;
        p.link_control(0, 7, target(track, "volume"));
        p.link_control(0, 7, target(track, "pan"));
        p.link_control(0, 8, target(track, "pan"));
        assert_eq!(p.controls, [ControlLink { channel: 0, controller: 8, target: target(track, "pan") }]);
        p.remove_track(track);
        assert!(p.controls.is_empty());
    }

    #[test]
    fn arrangements_keep_their_own_clips() {
        let mut p = Project::empty();
        let source = ClipSource::Pattern(p.patterns[0].id);
        let first = p.add_clip(p.lanes[0].id, 0, 3840, source);
        p.add_marker(960);
        p.add_arrangement(true);
        assert_eq!((p.arrangement.as_str(), p.clips.len(), p.markers.len()), ("Arrangement 2", 1, 1));
        assert_ne!(p.clips[0].id, first);
        p.clips.clear();
        p.add_arrangement(false);
        assert_eq!((p.arrangement.as_str(), p.clips.len(), p.arrangements.len()), ("Arrangement 3", 0, 2));
        p.use_arrangement(0);
        assert_eq!((p.arrangement.as_str(), p.clips[0].id), ("Arrangement 1", first));
        p.remove_arrangement();
        assert!(p.arrangements.len() == 1 && p.arrangement != "Arrangement 1");
        p.remove_arrangement();
        p.remove_arrangement();
        assert!(p.arrangements.is_empty());
    }

    #[test]
    fn lanes_inside_another_one_follow_it() {
        let mut p = Project::empty();
        let ids: Vec<LaneId> = p.lanes.iter().map(|l| l.id).collect();
        (p.lanes[1].inside, p.lanes[2].inside) = (true, true);
        assert_eq!(p.lane_parent(ids[2]).map(|l| l.id), Some(ids[0]));
        assert!(p.has_inside(ids[0]) && !p.has_inside(ids[1]) && p.lane_parent(ids[3]).is_none());
        (p.lanes[0].mute, p.lanes[0].folded) = (true, true);
        assert!(!p.is_lane_heard(ids[1]) && p.is_lane_heard(ids[3]) && !p.is_lane_shown(ids[2]));
        p.move_lane(ids[1], -1);
        assert!(p.lanes[0].id == ids[1] && !p.lanes[0].inside);
    }

    #[test]
    fn meters_change_at_bars_and_steps_can_be_filled() {
        let mut p = Project::starter();
        p.set_meter_at(4000, Some(Meter::new(3, 4)));
        assert_eq!(p.meters, [MeterChange { tick: 3840, meter: Meter::new(3, 4) }]);
        p.set_meter_at(0, Some(Meter::new(5, 4)));
        assert_eq!(p.meter, Meter::new(5, 4));
        p.set_meter_at(3840, None);
        assert!(p.meters.is_empty());
        let (pattern, channel) = (p.patterns[0].id, p.channels[0].id);
        p.euclid(pattern, channel, 5);
        let steps: Vec<usize> = p.patterns[0].notes_of(channel).iter().map(Note::step_index).collect();
        assert_eq!(steps, [0, 4, 7, 10, 13]);
        p.random_steps(pattern, channel, 0.5, 77);
        let count = p.patterns[0].notes_of(channel).len();
        assert!((3..14).contains(&count), "{count}");
    }

    #[test]
    fn slots_and_samples_have_limits_and_no_duplicates() {
        let mut p = Project::empty();
        let master = p.master().id;
        for _ in 0..MAX_SLOTS {
            assert!(p.add_effect(master, Device::built_in("eq")).is_some());
        }
        assert!(p.add_effect(master, Device::built_in("eq")).is_none());
        let a = p.add_sample("/tmp/kick.wav".into());
        assert_eq!(p.add_sample("/tmp/kick.wav".into()), a);
        assert!(p.used_samples().is_empty());
        p.add_channel("Kick", Device::sampler(a));
        assert_eq!(p.used_samples(), [a]);
    }

    #[test]
    fn takes_lie_below_each_other_and_one_is_chosen_for_a_part() {
        let mut p = Project::empty();
        let lane = p.add_lane();
        let other = p.add_lane();
        let sounds: Vec<_> = (0..3).map(|i| p.add_sample(format!("/tmp/take-{i}.wav").into())).collect();
        let takes: Vec<_> = sounds.iter().map(|s| (*s, 960, 3840)).collect();
        let master = p.master().id;
        let last = p.add_takes(lane, master, &takes).unwrap();
        let names: Vec<_> = p.lane_group(lane).iter().map(|l| l.name.clone()).collect();
        assert_eq!(names[1..], ["Take 1", "Take 2"]);
        assert_eq!(p.lane_group(other).len(), 1);
        let heard = |p: &Project, tick: Tick| -> Vec<SampleId> {
            let on = p.clips.iter().filter(|c| !c.mute && c.start <= tick && tick < c.end());
            on.filter_map(|c| if let ClipSource::Audio { sample, .. } = c.source { Some(sample) } else { None }).collect()
        };
        assert_eq!(heard(&p, 2000), [sounds[2]]);
        assert_eq!(p.takes_beside(last).len(), 2);
        let first = p.clips.iter().find(|c| c.mute).unwrap().id;
        let part = p.split_clip(first, 1920).unwrap();
        p.split_clip(part, 2880);
        p.hear_take(part);
        assert_eq!((heard(&p, 1000), heard(&p, 2000), heard(&p, 3000)), (vec![sounds[2]], vec![sounds[0]], vec![sounds[2]]));
        let middle = p.clips.iter().find(|c| c.lane == lane && c.mute).unwrap().id;
        p.hear_take(middle);
        assert!([1000, 2000, 3000].iter().all(|t| heard(&p, *t) == [sounds[2]]));
        p.add_takes(lane, master, &[(sounds[0], 9600, 960), (sounds[1], 9600, 960)]);
        assert_eq!(p.lane_group(lane).len(), 3, "free tracks are used again");
    }

    #[test]
    fn a_damaged_project_is_made_playable() {
        let mut p = Project::starter();
        let tracks: Vec<_> = p.tracks.iter().map(|t| t.id).collect();
        p.track_mut(tracks[1]).unwrap().sends = vec![Send::new(tracks[2], 1.0)];
        p.track_mut(tracks[2]).unwrap().sends = vec![Send::new(tracks[1], 1.0)];
        p.channels[0].track = TrackId(9999);
        p.patterns.clear();
        p.bpm = 1.0;
        p.repair();
        assert!(!p.reaches(tracks[1], tracks[2]) || !p.reaches(tracks[2], tracks[1]));
        assert_eq!(p.channels[0].track, tracks[0]);
        assert_eq!((p.patterns.len(), p.bpm), (1, 20.0));
    }
}
