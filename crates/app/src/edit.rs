use std::path::{Path, PathBuf};
use std::time::Duration;

use iced::Task;
use zeststepper_audio::sample_file;
use zeststepper_engine::{PluginOwner, live};
use zeststepper_model::edit::COLORS;
use zeststepper_model::{
    ChannelId, ClipSource, Device, LaneId, Note, ParamOwner, ParamTarget, Patch, PluginRef, Project, SampleId, SlotId,
    TICKS_PER_QUARTER, TICKS_PER_STEP, Tick, TrackId,
};

use crate::app::App;
use crate::pads::{How, PadAct};
use crate::dialogs::Dialog;
use crate::message::{DeviceChoice, Dock, Message, Naming};
use crate::params;
use crate::patch_view::Pick;
use crate::samples::Loaded;

pub fn free_lane(project: &mut Project, start: Tick, length: Tick) -> LaneId {
    let end = start + length;
    let free = |lane: LaneId| !project.clips.iter().any(|c| c.lane == lane && c.start < end && start < c.end());
    let found = project.lanes.iter().map(|l| l.id).find(|id| free(*id));
    found.unwrap_or_else(|| project.add_lane())
}

pub fn sample_ticks(seconds: f64, bpm: f64) -> Tick {
    (seconds * bpm / 60.0 * TICKS_PER_QUARTER as f64).round().max(1.0) as Tick
}

pub fn parse_value(target: &ParamTarget, unit: &str, text: &str) -> Option<f32> {
    let text = text.trim().to_lowercase().replace(',', ".");
    let digits: String = text.chars().take_while(|c| c.is_ascii_digit() || "+-.".contains(*c)).collect();
    let mut value: f32 = digits.parse().ok()?;
    let rest = text[digits.len()..].trim_start_matches([' ', '%']);
    if rest.starts_with('k') {
        value *= 1000.0;
    }
    if unit == "ms" && rest == "s" {
        value *= 1000.0;
    }
    let param = target.param.as_str();
    let mix = matches!(target.owner, ParamOwner::ChannelMix(_) | ParamOwner::Track(_));
    Some(match param {
        "volume" if mix => 10f32.powf(value / 40.0),
        _ if param.starts_with("send:") => 10f32.powf(value / 40.0),
        "pan" if mix && rest.starts_with('l') => -value.abs() / 100.0,
        "pan" | "width" if mix => value / 100.0,
        "slot_mix" => value / 100.0,
        "swing" if mix || target.owner == ParamOwner::Project => value / 100.0,
        _ => value,
    })
}

pub fn player_of(path: &Path) -> &'static str {
    if sample_file::is_sfz(path) {
        "sfz"
    } else if sample_file::is_font(path) {
        "soundfont"
    } else {
        "sampler"
    }
}

fn plays(kind: &str, player: &str) -> bool {
    let is_font = |kind: &str| matches!(kind, "soundfont" | "sfz");
    if is_font(player) { kind == player } else { !is_font(kind) && zeststepper_dsp::takes_sample(kind) }
}

pub fn put_sample(device: &mut Device, id: SampleId) {
    if let Device::BuiltIn { kind, params, sample } = device {
        *sample = Some(id);
        match kind.as_str() {
            "convolver" => _ = params.insert("space".into(), zeststepper_dsp::effects::convolver::OWN as f32),
            "wavetable" => _ = params.insert("table".into(), zeststepper_dsp::instruments::wavetable::OWN as f32),
            _ => {}
        }
    }
}

pub const DEFAULT_PART: (f32, f32) = (110.0, 20.0);

pub fn device_for(sample: SampleId, player: &str) -> Device {
    Device::BuiltIn { kind: player.into(), params: Default::default(), sample: Some(sample) }
}

impl App {
    pub fn device_of(&self, choice: &DeviceChoice) -> Option<(String, Device)> {
        match choice {
            DeviceChoice::BuiltIn(kind) => {
                let name = zeststepper_dsp::device(kind)?.name;
                Some((name.into(), Device::built_in(kind)))
            }
            DeviceChoice::Plugin(key) => {
                let entry = self.catalog.iter().find(|e| e.key == *key)?;
                let plugin = PluginRef {
                    format: key.format.clone(),
                    uri: key.uri.clone(),
                    name: entry.name.clone(),
                    info: entry.info.clone().into(),
                    ..PluginRef::default()
                };
                Some((entry.name.clone(), Device::Plugin(plugin)))
            }
            DeviceChoice::Patch(false) => Some(("Patch".into(), Device::Patch(Patch::effect()))),
            DeviceChoice::Patch(true) => {
                let mut patch = Patch::instrument();
                patch.add(Device::built_in("synth"), true, DEFAULT_PART);
                Some(("Patch".into(), Device::Patch(patch)))
            }
            DeviceChoice::Pads => Some(("Drum Pads".into(), Device::Patch(crate::patches::kit()))),
        }
    }

    pub fn capture_plugin(&mut self, owner: PluginOwner) {
        let notices = self.controller.plugins.save_states(Some(owner), Duration::from_millis(800));
        self.plugin_notices(notices);
    }

    pub fn select_channel(&mut self, id: ChannelId) {
        self.channel = Some(id);
        self.slot = None;
        self.sound_clip = None;
        self.notes.selected.clear();
        self.choose_live();
    }

    pub fn set_instrument(&mut self, replaced: Option<ChannelId>, choice: &DeviceChoice) {
        let Some((name, device)) = self.device_of(choice) else { return };
        let opens = matches!(device, Device::Plugin(_) | Device::Patch(_));
        let id = match replaced {
            Some(id) => {
                self.capture_plugin(PluginOwner::Channel(id));
                let paths: Vec<(SampleId, PathBuf)> = self.project().samples.iter().map(|s| (s.id, s.path.clone())).collect();
                self.edit("Change instrument", |p| {
                    let Some(channel) = p.channel_mut(id) else { return };
                    let kept = match &channel.device {
                        Device::BuiltIn { sample, .. } => *sample,
                        _ => None,
                    };
                    let player = kept.and_then(|id| paths.iter().find(|s| s.0 == id)).map_or("sampler", |s| player_of(&s.1));
                    channel.device = device;
                    match &mut channel.device {
                        Device::BuiltIn { kind, sample, .. } if kept.is_some() && plays(kind, player) => {
                            *sample = kept;
                        }
                        _ => channel.name = name,
                    }
                });
                id
            }
            None => self.edit("Add instrument", |p| {
                let id = p.add_channel(&name, device);
                let track = p.add_track(&name);
                if let Some(channel) = p.channel_mut(id) {
                    channel.track = track;
                }
                id
            }),
        };
        self.select_channel(id);
        if opens {
            self.show_page(Dock::Device);
        }
    }

    pub fn add_effect(&mut self, track: TrackId, choice: &DeviceChoice) {
        let Some((_, device)) = self.device_of(choice) else { return };
        match self.edit("Add effect", |p| p.add_effect(track, device)) {
            Some(slot) => {
                self.track = track;
                self.slot = Some(slot);
                self.show_page(Dock::Device);
            }
            None => self.error(format!("A mixer track holds {} effects at most", zeststepper_model::MAX_SLOTS)),
        }
    }

    pub fn remove_slot(&mut self, id: SlotId) {
        self.capture_plugin(PluginOwner::Slot(id));
        self.edit("Remove effect", |p| p.remove_effect(id));
        if self.shows(Dock::Device) && self.slot.is_none() {
            self.show_page(Dock::Mixer);
        }
    }

    pub fn remove_channel(&mut self, id: ChannelId) {
        self.capture_plugin(PluginOwner::Channel(id));
        self.edit("Remove channel", |p| p.remove_channel(id));
    }

    pub fn add_sample_channel(&mut self, path: PathBuf) -> Task<Message> {
        let player = player_of(&path);
        let id = self.edit("Add sample", |p| {
            let sample = p.add_sample(path);
            let name = p.sample(sample).map(|s| s.name.clone()).unwrap_or_default();
            let id = p.add_channel(&name, device_for(sample, player));
            let track = p.add_track(&name);
            if let Some(channel) = p.channel_mut(id) {
                channel.track = track;
            }
            id
        });
        self.select_channel(id);
        self.load_samples(Default::default())
    }

    pub fn replace_sample(&mut self, path: PathBuf) -> Task<Message> {
        let slot = self.slot.and_then(|id| self.project().slot(id));
        if let Some(id) = slot.filter(|s| matches!(&s.device, Device::BuiltIn { kind, .. } if kind == "convolver")).map(|s| s.id) {
            self.edit("Change sample", |p| {
                let new = p.add_sample(path);
                if let Some(slot) = p.slot_mut(id) {
                    put_sample(&mut slot.device, new);
                }
            });
            return self.load_samples(Default::default());
        }
        let player = player_of(&path);
        if self.pads_are_open() {
            return self.pad_act(PadAct::Add(vec![path], How::Next));
        }
        if let Some((owner, patch)) = self.open_patch() {
            let takes = |device: &Device| matches!(device, Device::BuiltIn { kind, .. } if plays(kind, player));
            let part = self.picked_part().filter(|p| p.device(self.project()).is_some_and(takes));
            if part.is_none() && !patch.plays {
                self.error("Choose a device in the patch that plays samples");
                return Task::none();
            }
            let new = self.edit("Change sample", |p| {
                let new = p.add_sample(path);
                if let Some(device) = part.and_then(|part| part.device_mut(p)) {
                    put_sample(device, new);
                    return None;
                }
                match owner.device_mut(p) {
                    Some(Device::Patch(patch)) => patch.add(device_for(new, player), true, DEFAULT_PART),
                    _ => None,
                }
            });
            self.pick = new.map_or(self.pick, Pick::Part);
            return self.load_samples(Default::default());
        }
        match self.channel {
            Some(id) => self.put_sound_in(id, path),
            None => self.add_sample_channel(path),
        }
    }

    pub fn put_sound_in(&mut self, id: ChannelId, path: PathBuf) -> Task<Message> {
        let player = player_of(&path);
        self.edit("Change sample", |p| {
            let new = p.add_sample(path);
            let name = p.sample(new).map(|s| s.name.clone()).unwrap_or_default();
            if let Some(channel) = p.channel_mut(id) {
                match &mut channel.device {
                    Device::BuiltIn { kind, .. } if plays(kind, player) => put_sample(&mut channel.device, new),
                    device => *device = device_for(new, player),
                }
                channel.name = name;
            }
        });
        self.load_samples(Default::default())
    }

    pub fn place_sample(&mut self, path: PathBuf, at: Option<f64>, lane: Option<LaneId>) -> Task<Message> {
        let at = at.unwrap_or_else(|| {
            let bar = self.project().meter.ticks_per_bar() as f64;
            if self.song_mode { (self.tick() / bar).floor() * bar } else { 0.0 }
        });
        let id = self.edit("Add sample", |p| p.add_sample(path));
        self.placing.insert(id, (at, lane));
        self.place_loaded(id);
        self.load_samples(Default::default())
    }

    pub fn place_loaded(&mut self, id: SampleId) {
        let Some(seconds) = self.samples.bank.get(&id).map(|s| s.seconds()) else { return };
        let Some((at, chosen)) = self.placing.remove(&id) else { return };
        let start = at.round() as Tick;
        let clip = self.edit("Place sample", |p| {
            let length = sample_ticks(seconds, p.bpm);
            let lane = chosen.unwrap_or_else(|| free_lane(p, start, length));
            let track = p.master().id;
            p.add_clip(lane, start, length, ClipSource::audio(id, track))
        });
        self.song.selected = [clip].into();
        self.set_song_mode(true);
    }

    pub fn sample_loaded(&mut self, result: Result<Loaded, (SampleId, String)>) {
        match result {
            Ok(loaded) => {
                let id = loaded.id;
                self.samples.add(loaded);
                self.sync();
                self.place_loaded(id);
            }
            Err((id, message)) => {
                self.placing.remove(&id);
                self.samples.missing.insert(id, message.clone());
                self.error(message);
            }
        }
    }

    pub fn automate(&mut self, target: ParamTarget) {
        let Some(param) = params::get(self.project(), &self.controller.plugins, &target) else { return };
        if let Some(known) = self.project().automations.iter().find(|a| a.target == target).map(|a| a.id) {
            self.song.brush = ClipSource::Automation(known);
            self.toast("This control already has an automation clip. It is ready to place in the song.");
            return;
        }
        let owner = params::owner_name(self.project(), &target);
        let name = format!("{owner} {}", param.name);
        let bar = self.project().meter.ticks_per_bar();
        let start = if self.song_mode { (self.tick() / bar as f64).floor() as Tick * bar } else { 0 };
        let clip = self.edit("Automate", |p| {
            let id = p.add_automation(&name, target, param.value, bar * 4);
            let lane = free_lane(p, start, bar * 4);
            p.add_clip(lane, start, bar * 4, ClipSource::Automation(id))
        });
        self.song.selected = [clip].into();
        self.set_song_mode(true);
        self.toast(format!("Added an automation clip for {name}"));
    }

    pub fn rename(&mut self, what: &Naming, name: String) {
        let what = what.clone();
        self.edit("Rename", |p| match what {
            Naming::Channel(id) => {
                if let Some(channel) = p.channel_mut(id) {
                    channel.name = name;
                }
            }
            Naming::Track(id) => {
                if let Some(track) = p.track_mut(id) {
                    track.name = name;
                }
            }
            Naming::Pattern(id) => {
                if let Some(pattern) = p.pattern_mut(id) {
                    pattern.name = name;
                }
            }
            Naming::Lane(id) => {
                if let Some(lane) = p.lanes.iter_mut().find(|l| l.id == id) {
                    lane.name = name;
                }
            }
            Naming::Marker(tick) => {
                if let Some(marker) = p.markers.iter_mut().find(|m| m.tick == tick) {
                    marker.name = name;
                }
            }
            Naming::Arrangement => p.arrangement = name,
            Naming::Group(id) => {
                if let Some(channel) = p.channel_mut(id) {
                    channel.group = name;
                }
            }
            Naming::Preset(_) | Naming::TrackPreset(_) | Naming::Template | Naming::Tag(_) | Naming::Transpose(_) => {}
        });
    }

    pub fn recolour(&mut self, what: Naming, color: u32) {
        self.edit("Change colour", |p| match what {
            Naming::Channel(id) => {
                if let Some(channel) = p.channel_mut(id) {
                    channel.color = color;
                }
            }
            Naming::Track(id) => {
                if let Some(track) = p.track_mut(id) {
                    track.color = color;
                }
            }
            Naming::Pattern(id) => {
                if let Some(pattern) = p.pattern_mut(id) {
                    pattern.color = color;
                }
            }
            Naming::Lane(id) => {
                if let Some(lane) = p.lanes.iter_mut().find(|l| l.id == id) {
                    lane.color = color;
                }
            }
            Naming::Marker(_) | Naming::Preset(_) | Naming::Arrangement | Naming::Group(_) | Naming::TrackPreset(_) | Naming::Template | Naming::Tag(_) | Naming::Transpose(_) => {}
        });
    }

    pub fn color_of(&self, what: &Naming) -> Option<u32> {
        let project = self.project();
        match what {
            Naming::Channel(id) => project.channel(*id).map(|c| c.color),
            Naming::Track(id) => project.track(*id).map(|t| t.color),
            Naming::Pattern(id) => project.pattern(*id).map(|p| p.color),
            Naming::Lane(id) => project.lanes.iter().find(|l| l.id == *id).map(|l| l.color),
            _ => None,
        }
    }

    pub fn another_colour(&mut self, what: Naming) {
        let Some(old) = self.color_of(&what) else { return };
        let others: Vec<u32> = COLORS.into_iter().filter(|c| *c != old).collect();
        let at = (self.seed() >> 32) as usize % others.len();
        self.recolour(what, others[at]);
    }

    pub fn start_rename(&mut self, what: Naming) -> Task<Message> {
        let project = self.project();
        let text = match &what {
            Naming::Channel(id) => project.channel(*id).map(|c| c.name.clone()),
            Naming::Track(id) => project.track(*id).map(|t| t.name.clone()),
            Naming::Pattern(id) => project.pattern(*id).map(|p| p.name.clone()),
            Naming::Lane(id) => project.lanes.iter().find(|l| l.id == *id).map(|l| l.name.clone()),
            Naming::Marker(tick) => project.markers.iter().find(|m| m.tick == *tick).map(|m| m.name.clone()),
            Naming::Arrangement => Some(project.arrangement.clone()),
            Naming::Group(id) => project.channel(*id).map(|c| c.group.clone()),
            Naming::Template => Some(self.project_name()),
            Naming::TrackPreset(id) => project.track(*id).map(|t| t.name.clone()),
            Naming::Transpose(_) => Some("12".into()),
            Naming::Preset(_) | Naming::Tag(_) => None,
        };
        self.dialog = Some(Dialog::Rename { what, text: text.unwrap_or_default() });
        focus_input()
    }

    pub fn type_value(&mut self, target: ParamTarget) -> Task<Message> {
        let param = params::get(self.project(), &self.controller.plugins, &target);
        let text = param.map(|p| p.text()).unwrap_or_default();
        self.dialog = Some(Dialog::Value { target, text });
        focus_input()
    }

    pub fn submit(&mut self) {
        match self.dialog.take() {
            Some(Dialog::Rename { what: Naming::Preset(owner), text }) => self.save_preset(owner, &text),
            Some(Dialog::Rename { what: Naming::TrackPreset(id), text }) => self.save_track_preset(id, &text),
            Some(Dialog::Rename { what: Naming::Template, text }) => self.save_template(&text),
            Some(Dialog::Rename { what: Naming::Tag(key), text }) => {
                let tag = text.trim().to_lowercase();
                if !tag.is_empty() && !self.settings.is_tagged(&key, &tag) {
                    self.settings.toggle_tag(&key, &tag);
                    self.settings_changed();
                }
            }
            Some(Dialog::Rename { what: Naming::Transpose(id), text }) => match text.trim().trim_start_matches('+').parse::<i32>() {
                Ok(by) => self.edit("Transpose pattern", |p| p.transpose_pattern(id, by)),
                Err(_) => self.error(format!("\"{text}\" is not a whole number")),
            },
            Some(Dialog::Rename { what, text }) if !text.trim().is_empty() => self.rename(&what, text.trim().into()),
            Some(Dialog::Formula(draft)) => self.use_formula(draft),
            Some(Dialog::Value { target, text }) => {
                let Some(param) = params::get(self.project(), &self.controller.plugins, &target) else { return };
                match parse_value(&target, param.spec.unit, &text) {
                    Some(value) => self.set_param(target, param.spec.clamp(value), true),
                    None => self.error(format!("\"{text}\" is not a number")),
                }
            }
            _ => {}
        }
    }

    pub fn brush_like(&mut self, id: zeststepper_model::ClipId) {
        if let Some(clip) = self.project().clips.iter().find(|c| c.id == id) {
            self.song.brush = clip.source;
        }
    }

    pub fn set_param(&mut self, target: ParamTarget, value: f32, once: bool) {
        self.hint = Some(target.clone());
        let label = params::get(self.project(), &self.controller.plugins, &target).map(|p| p.name).unwrap_or_default();
        let key = format!("{target:?}");
        let tempo = target.owner == ParamOwner::Project && target.param == "tempo";
        let before = params::get(self.project(), &self.controller.plugins, &target).map(|p| p.value);
        let seconds = match target.owner {
            ParamOwner::Clip(id) => self.clip_seconds(id),
            _ => 0.0,
        };
        let change = |p: &mut Project| match target.owner {
            ParamOwner::Clip(id) => p.fit_clip(id, seconds, |gain, sound| params::set_clip(&target.param, value, gain, sound)),
            _ => params::set(p, &target, value),
        };
        if once {
            self.edit(&label, change);
        } else {
            self.drag_edit(&key, &label, change);
        }
        if let ParamOwner::Clip(id) = target.owner {
            self.brush_like(id);
        }
        if tempo {
            self.send_tempo();
        }
        if let Some(before) = before {
            self.note_motion(&target, before, value);
        }
        if once && !self.motions.list.is_empty() {
            self.finish_motions();
        }
    }

    pub fn fill_steps(&mut self, channel: ChannelId, every: usize) {
        let pattern = self.pattern;
        self.edit("Fill steps", |p| {
            let steps = p.pattern(pattern).map_or(0, |p| p.steps);
            for step in 0..steps {
                p.toggle_step(pattern, channel, step, step % every == 0);
            }
        });
    }

    pub fn shift_steps(&mut self, channel: ChannelId, by: i32) {
        let pattern = self.pattern;
        self.edit("Shift notes", |p| {
            let Some(length) = p.pattern(pattern).map(|p| p.length() as i64) else { return };
            let notes = p.pattern(pattern).map(|p| p.notes_of(channel).to_vec()).unwrap_or_default();
            let moved = notes.into_iter().map(|n| {
                let start = (n.start as i64 + by as i64 * TICKS_PER_STEP as i64).rem_euclid(length);
                Note { start: start as Tick, ..n }
            });
            p.set_notes(pattern, channel, moved.collect());
        });
    }

    pub fn write_played(&mut self) {
        let project = self.project();
        let Some(phrase) = self.played.last_phrase(project.bpm) else {
            return self.toast("Nothing has been played yet");
        };
        let bar = project.meter.ticks_per_bar();
        let from = phrase.place.map_or(0, |tick| tick.round() as Tick % bar.max(1));
        let end = phrase.notes.iter().map(|(_, n)| from + n.start + 1).max().unwrap_or(1);
        let steps = (end.div_ceil(bar) * bar).div_ceil(TICKS_PER_STEP).min(zeststepper_model::MAX_STEPS as Tick) as usize;
        let mut new = None;
        self.edit("Write what was played", |p| {
            let id = p.add_pattern();
            new = Some(id);
            if let Some(pattern) = p.pattern_mut(id) {
                (pattern.name, pattern.steps) = ("Played".into(), steps);
            }
            let mut parts: std::collections::BTreeMap<ChannelId, Vec<Note>> = Default::default();
            for (channel, note) in phrase.notes.iter().filter(|(id, _)| p.channel(*id).is_some()) {
                parts.entry(*channel).or_default().push(Note { start: from + note.start, ..*note });
            }
            let limit = steps as Tick * TICKS_PER_STEP;
            for (channel, notes) in parts {
                p.set_notes(id, channel, notes.into_iter().filter(|n| n.start < limit).collect());
            }
        });
        if let Some(id) = new {
            self.choose_pattern(id);
            self.toast("Wrote what was played into a new pattern");
        }
    }

    pub fn replace_passed(&mut self, is_recording: bool) {
        let now = self.pattern_tick().filter(|_| is_recording && self.settings.replaces);
        let last = std::mem::replace(&mut self.passed, now);
        let (Some(now), Some(channel)) = (now, self.channel) else { return };
        let last = last.unwrap_or(if now < TICKS_PER_STEP as f64 { 0.0 } else { now });
        let gone = |start: Tick| {
            let start = start as f64;
            if now >= last { start >= last && start < now } else { start >= last || start < now }
        };
        let is_old = |note: &Note| gone(note.start) && !self.fresh.contains(&(channel, note.start, note.key));
        let kept: Vec<Note> = self.current_pattern().notes_of(channel).iter().filter(|n| !is_old(n)).copied().collect();
        if kept.len() < self.current_pattern().notes_of(channel).len() {
            let pattern = self.pattern;
            self.drag_edit("recording", "Record notes", |p| p.set_notes(pattern, channel, kept));
        }
    }

    pub fn record_live(&mut self, notes: Vec<(ChannelId, live::Taken)>) {
        let grid = self.notes.snap.ticks(self.project().meter).clamp(1, TICKS_PER_STEP * 4);
        let length = self.current_pattern().length();
        for (channel, mut live) in notes {
            let heard = self.auditions.iter().position(|a| live.on && *a == (channel, live.key));
            match heard {
                Some(at) => _ = self.auditions.swap_remove(at),
                None => self.played.keep(channel, live),
            }
            if self.song_mode {
                let pattern = ClipSource::Pattern(self.pattern);
                let inside = |c: &&zeststepper_model::Clip| {
                    c.source == pattern && (c.start as f64) <= live.tick && live.tick < c.end() as f64
                };
                match self.project().clips.iter().find(inside) {
                    Some(clip) => live.tick = (live.tick - clip.start as f64 + clip.offset as f64) % length as f64,
                    None if live.on => live.recording = false,
                    None => {}
                }
            }
            if let Some(note) = self.take.feed(channel, live, length, grid) {
                let pattern = self.pattern;
                self.fresh.insert((channel, note.start, note.key));
                self.drag_edit("recording", "Record notes", |p| {
                    let mut notes = p.pattern(pattern).map(|p| p.notes_of(channel).to_vec()).unwrap_or_default();
                    notes.retain(|n| (n.start, n.key) != (note.start, note.key));
                    notes.push(note);
                    p.set_notes(pattern, channel, notes);
                });
            }
        }
    }
}

pub fn focus_input() -> Task<Message> {
    Task::batch([
        iced::widget::operation::focus(crate::dialogs::INPUT_ID),
        iced::widget::operation::select_all(crate::dialogs::INPUT_ID),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_values_are_read_in_the_unit_that_is_shown() {
        let track = |param: &str| params::track(TrackId(1), param);
        assert_eq!(parse_value(&track("volume"), "", "0 dB"), Some(1.0));
        assert_eq!(parse_value(&track("pan"), "", "50% left"), Some(-0.5));
        assert_eq!(parse_value(&track("width"), "", "150%"), Some(1.5));
        let slot = |param: &str| params::slot(SlotId(1), param);
        assert_eq!(parse_value(&slot("cutoff"), "Hz", "1,5 kHz"), Some(1500.0));
        assert_eq!(parse_value(&slot("release"), "ms", "2 s"), Some(2000.0));
        assert_eq!(parse_value(&slot("mix"), "%", "40"), Some(40.0));
        assert_eq!(parse_value(&slot("mix"), "%", "loud"), None);
    }

    #[test]
    fn a_clip_goes_to_the_first_lane_with_room() {
        let mut p = Project::empty();
        let source = ClipSource::Pattern(p.patterns[0].id);
        let (first, second) = (p.lanes[0].id, p.lanes[1].id);
        p.add_clip(first, 0, 1000, source);
        assert_eq!(free_lane(&mut p, 1000, 500), first);
        assert_eq!(free_lane(&mut p, 999, 500), second);
        for lane in p.lanes.clone() {
            p.add_clip(lane.id, 0, 9000, source);
        }
        let count = p.lanes.len();
        free_lane(&mut p, 0, 10);
        assert_eq!(p.lanes.len(), count + 1);
    }
}
