use std::collections::HashMap;
use std::sync::Arc;

use zeststepper_dsp::{Feel, ParamSpec, Sample};
use zeststepper_model::automation::{Curve, Point};
use zeststepper_model::play::Heard;
use zeststepper_model::{
    Arp, Automation, ChannelId, Clip, ClipSource, Echo, EffectSlot, LaneId, MeterMap, NoteValue, ParamOwner, PatternId, Project, SlotId, Source, Zone,
    TICKS_PER_QUARTER, TICKS_PER_STEP, TempoMap, Wave,
};

use crate::bank::SampleBank;
use crate::graph::ParamRef;

const FADE: f64 = 0.002;
const STEEP: u32 = 2;
pub const LEAD: f64 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayMode {
    Pattern(PatternId),
    Song,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteEvent {
    pub start: f64,
    pub end: f64,
    pub channel: u32,
    pub key: f32,
    pub velocity: f32,
    pub pan: f32,
    pub slide: bool,
    pub chance: f32,
    pub feel: Feel,
}

#[derive(Debug, Clone)]
pub struct AudioClip {
    pub start: f64,
    pub end: f64,
    pub from: f64,
    pub seconds: (f64, f64),
    pub fades: (f64, f64),
    pub cross: (bool, bool),
    pub speed: f64,
    pub reverse: bool,
    pub sample: Arc<Sample>,
    pub track: u32,
    pub gain: f32,
}

#[derive(Debug, Clone)]
pub struct AutomationClip {
    pub start: f64,
    pub end: f64,
    pub offset: f64,
    pub automation: Arc<Automation>,
}

#[derive(Debug, Clone)]
pub struct AutomationLane {
    pub target: ParamRef,
    pub base: f32,
    pub clips: Vec<AutomationClip>,
}

impl AudioClip {
    pub fn at(&self, at: f64, rate: f64) -> (f32, f32) {
        let (start, end) = self.seconds;
        let cut_in = self.from > 0.0 || self.reverse || self.fades.0 > 0.0 || self.cross.0;
        let bent = |x: f64, cross: bool| {
            let x = x.min(1.0) as f32;
            if cross { (x * std::f32::consts::FRAC_PI_2).sin() } else { x }
        };
        let fade_in = if cut_in { bent((at - start) / self.fades.0.max(FADE), self.cross.0) } else { 1.0 };
        let gain = self.gain * fade_in * bent((end - at) / self.fades.1.max(FADE), self.cross.1);
        let place = (at - start + self.from) * self.speed;
        let place = if self.reverse { self.sample.len() as f64 - 1.0 - place } else { place };
        let (left, right) = self.sample.heard(place, self.speed / rate, None);
        (left * gain, right * gain)
    }
}

impl ModSource {
    pub fn keep_level(&mut self, old: &Self) {
        match (self, old) {
            (Self::Follow { level, .. }, Self::Follow { level: old, .. }) => *level = *old,
            (Self::Note { level, wanted, .. }, Self::Note { level: old, wanted: old_wanted, .. }) => {
                (*level, *wanted) = (*old, *old_wanted);
            }
            _ => {}
        }
    }
}

impl AutomationLane {
    pub fn value_at(&self, tick: f64) -> f32 {
        value_at(&self.clips, self.base, tick)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ModSource {
    Lfo { wave: Wave, ticks: f64, phase: f64, skew: f32 },
    Follow { track: usize, attack: f32, release: f32, level: f32 },
    Note { channel: u32, value: NoteValue, glide: f32, level: f32, wanted: f32 },
}

#[derive(Debug, Clone)]
pub struct ModLane {
    pub target: ParamRef,
    pub base: f32,
    pub spec: ParamSpec,
    pub parts: Vec<(f32, ModSource)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Opening {
    pub slot: (u32, u32),
    pub spans: Vec<(f64, f64)>,
}

impl Opening {
    pub fn is_open(&self, tick: f64) -> bool {
        let next = self.spans.partition_point(|s| s.0 <= tick);
        next.checked_sub(1).is_some_and(|i| tick < self.spans[i].1)
    }
}

#[derive(Debug, Clone)]
pub struct Score {
    pub openings: Vec<Opening>,
    pub notes: Vec<NoteEvent>,
    pub audio: Vec<AudioClip>,
    pub automation: Vec<AutomationLane>,
    pub modulators: Vec<ModLane>,
    pub jumps: Vec<f64>,
    pub players: Vec<(Arp, Echo)>,
    pub zones: Vec<Zone>,
    pub tempo: TempoMap,
    pub meters: MeterMap,
    pub looped: Option<(f64, f64)>,
    pub length: f64,
}

impl Score {
    pub fn keep_levels(&mut self, old: &Self) {
        for lane in &mut self.modulators {
            if let Some(known) = old.modulators.iter().find(|m| m.target == lane.target) {
                lane.parts.iter_mut().zip(&known.parts).for_each(|(new, old)| new.1.keep_level(&old.1));
            }
        }
    }
}

impl Default for Score {
    fn default() -> Self {
        Self {
            openings: Vec::new(),
            notes: Vec::new(),
            audio: Vec::new(),
            automation: Vec::new(),
            modulators: Vec::new(),
            jumps: Vec::new(),
            players: Vec::new(),
            zones: Vec::new(),
            tempo: TempoMap::constant(120.0),
            meters: MeterMap::default(),
            looped: None,
            length: 0.0,
        }
    }
}

pub struct Resolver<'a> {
    pub channels: &'a HashMap<ChannelId, u32>,
    pub track: &'a dyn Fn(zeststepper_model::TrackId) -> Option<u32>,
    pub param: &'a dyn Fn(&zeststepper_model::ParamTarget) -> Option<(ParamRef, f32)>,
    pub spec: &'a dyn Fn(&zeststepper_model::ParamTarget) -> Option<ParamSpec>,
    pub gate: &'a dyn Fn(SlotId) -> Option<(u32, u32)>,
    pub samples: &'a SampleBank,
}

fn swung(start: f64, amount: f32) -> f64 {
    if (start / TICKS_PER_STEP as f64) as u64 % 2 == 1 {
        start + (amount.clamp(0.0, 1.0) * TICKS_PER_STEP as f32 * 0.5) as f64
    } else {
        start
    }
}

#[derive(Clone, Copy)]
struct Window {
    at: f64,
    offset: f64,
    length: f64,
}

impl Window {
    fn first(&self, repeat: f64) -> f64 {
        (self.offset / repeat).floor() * repeat - self.offset
    }
}

struct Parts {
    tempo: Vec<AutomationClip>,
    swing: Vec<AutomationClip>,
}

fn jumps(score: &Score) -> Vec<f64> {
    let sources = score.modulators.iter().flat_map(|m| &m.parts);
    let watched: Vec<u32> = sources.filter_map(|(_, s)| if let ModSource::Note { channel, .. } = s { Some(*channel) } else { None }).collect();
    let mut found: Vec<f64> = score.notes.iter().filter(|n| watched.contains(&n.channel)).map(|n| n.start).collect();
    for clip in score.automation.iter().flat_map(|l| &l.clips) {
        let points = clip.automation.points.windows(2);
        let is_jump = |p: &&[Point]| p[0].value != p[1].value && (p[0].curve == Curve::Hold || p[1].tick - p[0].tick <= STEEP);
        let inside = points.filter(is_jump).map(|p| clip.start + p[1].tick as f64 - clip.offset);
        found.push(clip.start);
        found.extend(inside.filter(|tick| (clip.start..clip.end).contains(tick)));
    }
    if !score.openings.is_empty() {
        let edges = score.openings.iter().flat_map(|o| &o.spans).flat_map(|s| [s.0, s.1]).chain(score.looped.map(|l| l.1));
        found.extend(edges.map(|tick| tick - LEAD).filter(|tick| tick.is_finite() && *tick > 0.0));
    }
    found.sort_by(f64::total_cmp);
    found.dedup();
    found
}

fn value_at(clips: &[AutomationClip], base: f32, tick: f64) -> f32 {
    let next = clips.partition_point(|c| c.start <= tick);
    match next.checked_sub(1).map(|i| &clips[i]) {
        Some(clip) => clip.automation.value_at((tick - clip.start).min(clip.end - clip.start) + clip.offset),
        None => base,
    }
}

fn add_pattern(
    notes: &mut Vec<NoteEvent>,
    project: &Project,
    id: PatternId,
    resolver: &Resolver,
    window: Window,
    swing: &[AutomationClip],
    wraps: bool,
) {
    let Some(pattern) = project.pattern(id) else { return };
    let repeat = pattern.length().max(1) as f64;
    for id in pattern.notes.keys() {
        let (Some(&index), Some(channel)) = (resolver.channels.get(id), project.channel(*id)) else { continue };
        let written: Vec<Heard> = pattern
            .played(*id)
            .iter()
            .map(|n| Heard {
                start: n.start as f64,
                end: n.start as f64 + n.length.max(1) as f64,
                key: n.key as f32 + n.fine * 0.01,
                velocity: n.velocity,
                pan: n.pan,
                slide: n.slide,
                chance: n.chance,
                feel: [n.release, n.cutoff, n.resonance, n.x, n.y],
            })
            .collect();
        let mut heard = Vec::new();
        for note in channel.arp.play(&written) {
            let mut from = window.first(repeat);
            while from < window.length {
                let amount = value_at(swing, project.swing, window.at + from + note.start) * channel.swing;
                let start = from + swung(note.start, amount);
                if start >= 0.0 && start < window.length {
                    let end = (start + note.end - note.start).min(window.length);
                    heard.push(Heard { start, end, ..note });
                }
                from += repeat;
            }
        }
        channel.echo.play(&mut heard);
        notes.extend(heard.into_iter().map(|n| {
            let start = if wraps { n.start % window.length } else { n.start };
            NoteEvent {
                start: window.at + start,
                end: window.at + start + n.end - n.start,
                channel: index,
                key: n.key,
                velocity: n.velocity,
                pan: n.pan,
                slide: n.slide,
                chance: n.chance,
                feel: Feel { release: n.feel[0], cutoff: n.feel[1], resonance: n.feel[2], x: n.feel[3], y: n.feel[4] },
            }
        }));
    }
}

fn add_automation(score: &mut Score, parts: &mut Parts, resolver: &Resolver, clip: AutomationClip) {
    let target = &clip.automation.target;
    match (target.owner, target.param.as_str()) {
        (ParamOwner::Project, "tempo") => parts.tempo.push(clip),
        (ParamOwner::Project, "swing") => parts.swing.push(clip),
        _ => {
            if let Some((reference, base)) = (resolver.param)(target) {
                match score.automation.iter_mut().find(|l| l.target == reference) {
                    Some(lane) => lane.clips.push(clip),
                    None => score.automation.push(AutomationLane { target: reference, base, clips: vec![clip] }),
                }
            }
        }
    }
}

fn add_moves(score: &mut Score, parts: &mut Parts, project: &Project, id: PatternId, resolver: &Resolver, window: Window) {
    let Some(pattern) = project.pattern(id) else { return };
    let repeat = pattern.length().max(1) as f64;
    for automation in &pattern.moves {
        let mut from = window.first(repeat);
        while from < window.length {
            let start = from.max(0.0);
            let clip = AutomationClip {
                start: window.at + start,
                end: window.at + (from + repeat).min(window.length),
                offset: start - from,
                automation: automation.clone(),
            };
            add_automation(score, parts, resolver, clip);
            from += repeat;
        }
    }
}

fn modulators(project: &Project, resolver: &Resolver) -> Vec<ModLane> {
    let mut lanes: Vec<ModLane> = Vec::new();
    for modulator in project.modulators.iter().filter(|m| m.on) {
        let found = (resolver.param)(&modulator.target).zip((resolver.spec)(&modulator.target));
        let Some(((target, base), spec)) = found else { continue };
        let source = match modulator.source {
            Source::Lfo { wave, quarters, phase, skew } => ModSource::Lfo {
                wave,
                ticks: quarters.max(0.01) as f64 * TICKS_PER_QUARTER as f64,
                phase: phase as f64,
                skew,
            },
            Source::Follow { track, attack, release } => {
                let Some(track) = (resolver.track)(track) else { continue };
                ModSource::Follow { track: track as usize, attack, release, level: 0.0 }
            }
            Source::Note { channel, value, glide } => {
                let Some(&channel) = resolver.channels.get(&channel) else { continue };
                ModSource::Note { channel, value, glide, level: 0.0, wanted: 0.0 }
            }
        };
        let part = (modulator.depth, source);
        match lanes.iter_mut().find(|l| l.target == target) {
            Some(lane) => lane.parts.push(part),
            None => lanes.push(ModLane { target, base, spec, parts: vec![part] }),
        }
    }
    lanes
}

fn audible_lanes(project: &Project) -> Vec<LaneId> {
    project.lanes.iter().map(|l| l.id).filter(|id| project.is_lane_heard(*id)).collect()
}

fn tempo_of(project: &Project, clips: &[AutomationClip]) -> TempoMap {
    const STEP: f64 = 60.0;
    let mut changes = Vec::new();
    for clip in clips {
        let count = ((clip.end - clip.start) / STEP).ceil() as usize;
        changes.extend((0..=count).map(|i| {
            let at = (i as f64 * STEP).min(clip.end - clip.start);
            (clip.start + at, clip.automation.value_at(at + clip.offset) as f64)
        }));
    }
    TempoMap::from_changes(project.bpm, changes)
}

fn openings(project: &Project, mode: PlayMode, resolver: &Resolver) -> Vec<Opening> {
    const ALWAYS: (f64, f64) = (0.0, f64::INFINITY);
    let lanes = audible_lanes(project);
    let mut clips: Vec<_> = project.clips.iter().filter(|c| !c.mute && lanes.contains(&c.lane)).collect();
    clips.sort_by_key(|c| c.start);
    let slots = project.tracks.iter().flat_map(|t| &t.slots).filter_map(|s| Some((s, (resolver.gate)(s.id)?)));
    let spans = |effect: &EffectSlot| match mode {
        _ if effect.only_in.is_empty() => vec![ALWAYS],
        PlayMode::Pattern(id) => effect.works_in(id).then_some(ALWAYS).into_iter().collect(),
        PlayMode::Song => {
            let mut spans: Vec<(f64, f64)> = Vec::new();
            for clip in clips.iter().filter(|c| matches!(c.source, ClipSource::Pattern(id) if effect.works_in(id))) {
                let (start, end) = (clip.start as f64, clip.end() as f64);
                match spans.last_mut().filter(|last| start <= last.1) {
                    Some(last) => last.1 = last.1.max(end),
                    None => spans.push((start, end)),
                }
            }
            spans
        }
    };
    slots.map(|(effect, slot)| Opening { slot, spans: spans(effect) }).collect()
}

pub fn compile(project: &Project, mode: PlayMode, resolver: &Resolver) -> Score {
    let mut score = Score {
        openings: openings(project, mode, resolver),
        meters: project.meter_map(),
        modulators: modulators(project, resolver),
        players: project.channels.iter().map(|c| (c.arp, c.echo)).collect(),
        zones: project.channels.iter().map(|c| c.zone).collect(),
        ..Score::default()
    };
    match mode {
        PlayMode::Pattern(id) => {
            let length = project.pattern(id).map_or(1, |p| p.length().max(1)) as f64;
            let window = Window { at: 0.0, offset: 0.0, length };
            let mut parts = Parts { tempo: Vec::new(), swing: Vec::new() };
            add_moves(&mut score, &mut parts, project, id, resolver, window);
            score.tempo = tempo_of(project, &parts.tempo);
            score.meters = MeterMap::new(project.meter, &[]);
            add_pattern(&mut score.notes, project, id, resolver, window, &parts.swing, true);
            score.length = length;
            score.looped = Some((0.0, length));
        }
        PlayMode::Song => compile_song(&mut score, project, resolver),
    }
    score.notes.sort_by(|a, b| a.start.total_cmp(&b.start));
    score.jumps = jumps(&score);
    score
}

fn compile_song(score: &mut Score, project: &Project, resolver: &Resolver) {
    let lanes = audible_lanes(project);
    let mut clips: Vec<_> = project.clips.iter().filter(|c| !c.mute && lanes.contains(&c.lane)).collect();
    clips.sort_by_key(|c| c.start);
    let mut parts = Parts { tempo: Vec::new(), swing: Vec::new() };
    let window = |clip: &Clip| Window { at: clip.start as f64, offset: clip.offset as f64, length: clip.length as f64 };
    for clip in &clips {
        match clip.source {
            ClipSource::Automation(id) => {
                if let Some(automation) = project.automation(id) {
                    let part = AutomationClip {
                        start: clip.start as f64,
                        end: clip.end() as f64,
                        offset: clip.offset as f64,
                        automation: automation.clone(),
                    };
                    add_automation(score, &mut parts, resolver, part);
                }
            }
            ClipSource::Pattern(id) => add_moves(score, &mut parts, project, id, resolver, window(clip)),
            ClipSource::Audio { .. } => {}
        }
    }
    let lanes = score.automation.iter_mut().map(|l| &mut l.clips);
    lanes.chain([&mut parts.tempo, &mut parts.swing]).for_each(|clips| clips.sort_by(|a, b| a.start.total_cmp(&b.start)));
    score.tempo = tempo_of(project, &parts.tempo);
    for (index, clip) in clips.iter().enumerate() {
        let (start, end) = (clip.start as f64, clip.end() as f64);
        match clip.source {
            ClipSource::Pattern(id) => {
                add_pattern(&mut score.notes, project, id, resolver, window(clip), &parts.swing, false);
            }
            ClipSource::Audio { sample, track, gain, sound } => {
                let found = resolver.samples.for_clip(sample, &sound, project.bpm);
                if let (Some((sample, speed)), Some(track)) = (found, (resolver.track)(track)) {
                    let at = |tick: f64| score.tempo.seconds_at(tick);
                    let (before, after) = if project.crossfade { overlaps(&clips, index) } else { (0, 0) };
                    let fade_in = sound.fade_in.max(before);
                    let fade_out = sound.fade_out.max(after);
                    let from = at(start) - at(start - clip.offset as f64);
                    let seconds = (at(start), at(end));
                    let fades = (at(start + fade_in as f64) - at(start), at(end) - at(end - fade_out as f64));
                    let cross = (before > 0, after > 0);
                    let reverse = sound.reverse;
                    score.audio.push(AudioClip { start, end, from, seconds, fades, cross, speed, reverse, sample, track, gain });
                }
            }
            ClipSource::Automation(_) => {}
        }
    }
    score.audio.sort_by_key(|c| c.track);
    score.length = project.song_length() as f64;
    let whole = score.meters.bar_at_or_after(score.length.max(1.0)) as f64;
    score.looped = Some(project.loop_region.map_or((0.0, whole), |(a, b)| (a as f64, b as f64)));
}

pub fn overlaps(clips: &[&Clip], index: usize) -> (u32, u32) {
    let clip = clips[index];
    let audio = |c: &&&Clip| c.lane == clip.lane && matches!(c.source, ClipSource::Audio { .. });
    let inside = |c: &&Clip| c.start < clip.start && c.end() > clip.end();
    let before = clips[..index].iter().filter(audio).filter(|c| !inside(c)).map(|c| c.end().saturating_sub(clip.start)).max();
    let after = clips[index + 1..].iter().filter(audio).filter(|c| c.end() > clip.end()).map(|c| clip.end().saturating_sub(c.start)).max();
    (before.unwrap_or(0).min(clip.length), after.unwrap_or(0).min(clip.length))
}
