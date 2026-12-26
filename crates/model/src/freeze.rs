use crate::{ClipSource, Device, Lane, LaneId, ParamOwner, Project, SampleId, Tick, TrackId};

impl Project {
    pub fn can_freeze(&self, id: TrackId) -> bool {
        let is_fed = self.tracks.iter().any(|t| t.sends.iter().any(|s| s.to == id));
        let is_split = self.channels.iter().any(|c| !c.outs.is_empty() && (c.track == id || c.outs.iter().any(|o| o.track == id)));
        id != self.master().id && self.track(id).is_some() && !is_fed && !is_split
    }

    pub fn for_freezing(&self, id: TrackId) -> Option<Self> {
        if !self.can_freeze(id) {
            return None;
        }
        let mut new = self.clone();
        let feeds: Vec<TrackId> = self.tracks.iter().map(|t| t.id).filter(|t| self.reaches(*t, id)).collect();
        for track in &mut new.tracks {
            (track.solo, track.frozen) = (false, None);
            if !feeds.contains(&track.id) {
                track.slots.clear();
            }
            if track.id == id {
                (track.volume, track.pan, track.width, track.mute, track.invert) = (1.0, 0.0, 1.0, false, false);
            }
        }
        for channel in new.channels.iter_mut() {
            channel.solo = false;
            if !feeds.contains(&channel.track) {
                channel.device = Device::built_in("");
            }
        }
        let fader = |owner| owner == ParamOwner::Track(id);
        let moved: Vec<_> = self.automations.iter().filter(|a| fader(a.target.owner)).map(|a| a.id).collect();
        new.clips.retain(|c| !matches!(c.source, ClipSource::Automation(a) if moved.contains(&a)));
        new.modulators.retain(|m| !fader(m.target.owner));
        new.loop_region = None;
        Some(new)
    }

    pub fn with_frozen(&self) -> Option<Self> {
        let frozen: Vec<(TrackId, SampleId)> = self.tracks.iter().filter_map(|t| Some((t.id, t.frozen?))).collect();
        let length = self.song_length();
        if frozen.is_empty() || length == 0 {
            return None;
        }
        let is_frozen = |id| frozen.iter().any(|f| f.0 == id);
        let mut new = self.clone();
        for channel in new.channels.iter_mut().filter(|c| is_frozen(c.track)) {
            channel.device = Device::built_in("");
        }
        new.tracks.iter_mut().filter(|t| is_frozen(t.id)).for_each(|t| t.slots.clear());
        new.clips.retain(|c| !matches!(c.source, ClipSource::Audio { track, .. } if is_frozen(track)));
        for (track, sample) in &frozen {
            let lane = new.frozen_lane();
            new.add_clip(lane, 0, length, ClipSource::audio(*sample, *track));
        }
        Some(new)
    }

    fn frozen_lane(&mut self) -> LaneId {
        let id = LaneId(self.fresh_id());
        let name = String::new();
        self.lanes.push(Lane { id, name, color: 0, mute: false, locked: false, inside: false, folded: false });
        id
    }

    pub fn freeze(&mut self, id: TrackId, sample: Option<SampleId>) {
        if let Some(track) = self.track_mut(id) {
            track.frozen = sample;
        }
    }

    pub fn replace_with_audio(&mut self, id: TrackId, sample: SampleId, length: Tick) -> Option<TrackId> {
        let old = self.track(id)?.clone();
        let new = self.add_track(&format!("{} audio", old.name));
        if new == self.master().id {
            return None;
        }
        if let Some(track) = self.track_mut(new) {
            (track.color, track.volume, track.pan, track.width, track.invert) = (old.color, old.volume, old.pan, old.width, old.invert);
            track.sends = old.sends;
        }
        let lane = self.add_lane();
        self.add_clip(lane, 0, length, ClipSource::audio(sample, new));
        if let Some(track) = self.track_mut(id) {
            (track.mute, track.solo) = (true, false);
        }
        Some(new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Note, ParamTarget};

    fn song() -> (Project, TrackId, TrackId) {
        let mut p = Project::empty();
        let (a, b) = (p.add_track("A"), p.add_track("B"));
        let channel = p.add_channel("Lead", Device::built_in("synth"));
        p.channel_mut(channel).unwrap().track = a;
        p.track_mut(a).unwrap().volume = 0.5;
        p.add_effect(a, Device::built_in("delay"));
        p.add_effect(b, Device::built_in("reverb"));
        let pattern = p.patterns[0].id;
        p.set_notes(pattern, channel, vec![Note::new(0, 960, 60)]);
        let lane = p.lanes[0].id;
        p.add_clip(lane, 0, 3840, ClipSource::Pattern(pattern));
        let fader = p.add_automation("Fader", ParamTarget { owner: ParamOwner::Track(a), param: "volume".into() }, 0.5, 3840);
        p.add_clip(lane, 0, 3840, ClipSource::Automation(fader));
        (p, a, b)
    }

    #[test]
    fn only_what_the_track_needs_is_rendered() {
        let (p, a, b) = song();
        let alone = p.for_freezing(a).unwrap();
        assert_eq!(alone.track(a).unwrap().volume, 1.0);
        assert_eq!(alone.track(a).unwrap().slots.len(), 1);
        assert!(alone.track(b).unwrap().slots.is_empty());
        assert_eq!(alone.clips.len(), 1);
    }

    #[test]
    fn a_track_that_others_play_into_is_not_frozen() {
        let (mut p, a, b) = song();
        assert!(p.can_freeze(b));
        assert!(p.set_send(a, b, Some(1.0)));
        assert!(!p.can_freeze(b) && p.for_freezing(b).is_none());
        assert!(!p.can_freeze(p.master().id));
    }

    #[test]
    fn a_frozen_track_plays_its_recording() {
        let (mut p, a, _) = song();
        assert!(p.with_frozen().is_none());
        let sample = p.add_sample("/tmp/frozen.wav".into());
        p.freeze(a, Some(sample));
        assert!(p.used_samples().contains(&sample));
        let playing = p.with_frozen().unwrap();
        assert!(playing.track(a).unwrap().slots.is_empty());
        assert_eq!(playing.track(a).unwrap().volume, 0.5);
        assert_eq!(playing.song_length(), p.song_length());
        let on_track = |c: &&crate::Clip| matches!(c.source, ClipSource::Audio { track, .. } if track == a);
        assert_eq!(playing.clips.iter().filter(on_track).count(), 1);
    }

    #[test]
    fn the_rendered_sound_replaces_the_track() {
        let (mut p, a, _) = song();
        let sample = p.add_sample("/tmp/a.wav".into());
        let new = p.replace_with_audio(a, sample, 3840).unwrap();
        assert!(p.track(a).unwrap().mute);
        assert_eq!((p.track(new).unwrap().volume, p.track(new).unwrap().slots.len()), (0.5, 0));
    }
}
