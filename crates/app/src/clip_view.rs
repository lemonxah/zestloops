use std::sync::Arc;

use iced::widget::{column, container, row, scrollable, space};
use iced::{Alignment, Element, Length, Task};
use zeststepper_dsp::{beat, stretch};
use zeststepper_engine::StretchKey;
use zeststepper_model::{ClipId, ClipSource, ParamOwner, Playback, SampleId, Sound, TrackId};

use crate::app::App;
use crate::device_view::{Named, Wave, param_cell};
use crate::files::blocking;
use crate::kit::{SMALL, TEXT, choose, icon_button, label, text_button};
use crate::message::{EditorAct, Message, SongAct};
use crate::params;
use crate::theme::{self, Look, colors};

impl App {
    pub fn clip_seconds(&self, id: ClipId) -> f64 {
        let clip = self.project().clips.iter().find(|c| c.id == id);
        match clip.map(|c| c.source) {
            Some(ClipSource::Audio { sample, .. }) => self.samples.bank.get(&sample).map_or(0.0, |s| s.seconds()),
            _ => 0.0,
        }
    }

    pub fn clip_playback(&self, sample: SampleId, sound: &Sound) -> Playback {
        let seconds = self.samples.bank.get(&sample).map_or(1.0, |s| s.seconds());
        sound.playback(seconds, self.project().bpm)
    }

    pub fn stretch_clips(&mut self) -> Task<Message> {
        let now = (self.history.revision(), self.samples.bank.version());
        if self.stretched_at == now || self.history.in_gesture() || !self.stretching.is_empty() {
            return Task::none();
        }
        self.stretched_at = now;
        let project = self.history.project();
        self.samples.bank.forget_unused(project);
        let missing = self.samples.bank.missing(project);
        self.stretching = missing.iter().copied().collect();
        Task::batch(missing.into_iter().filter_map(|key| {
            let sample = self.samples.bank.get(&key.0)?.clone();
            let work = move || (key, Arc::new(stretch(&sample, Playback::factor(key.1))));
            Some(Task::perform(blocking(work), |(key, sample)| Message::Stretched(key, sample)))
        }))
    }

    pub fn stretched(&mut self, key: StretchKey, sample: Arc<zeststepper_dsp::Sample>) {
        self.stretching.remove(&key);
        if self.samples.bank.contains_key(&key.0) {
            self.samples.bank.insert_stretched(key, sample);
            self.sync();
        }
    }

    pub fn find_tempo(&mut self, id: ClipId, fit: bool) -> Task<Message> {
        let clip = self.project().clips.iter().find(|c| c.id == id);
        let Some(ClipSource::Audio { sample, .. }) = clip.map(|c| c.source) else { return Task::none() };
        let Some(sound) = self.samples.bank.get(&sample).cloned() else { return Task::none() };
        Task::perform(blocking(move || beat::tempo(&sound)), move |tempo| Message::FoundTempo(id, fit, tempo))
    }

    pub fn found_tempo(&mut self, id: ClipId, fit: bool, tempo: Option<f64>) {
        let Some(bpm) = tempo else { return self.error("No steady beat was found in this sound") };
        let bpm = if fit { beat::closest(bpm, self.project().bpm) } else { bpm };
        let seconds = self.clip_seconds(id);
        let beats = beat::loop_beats(seconds, bpm);
        let bpm = beats.map_or(bpm, |n| n as f64 * 60.0 / seconds);
        if !fit {
            let bpm = (bpm * 100.0).round() / 100.0;
            self.edit("Tempo of a sound", |p| p.bpm = bpm);
            self.send_tempo();
            return self.toast(format!("The song now plays at {bpm} BPM"));
        }
        let beats = beats.unwrap_or_else(|| (seconds * bpm / 60.0).round().max(1.0) as u32);
        self.edit("Fit to the tempo", |p| {
            if let Some(clip) = p.clips.iter_mut().find(|c| c.id == id)
                && let ClipSource::Audio { sound, .. } = &mut clip.source
            {
                sound.beats = beats;
                (clip.offset, clip.length) = (0, beats as zeststepper_model::Tick * zeststepper_model::TICKS_PER_QUARTER);
            }
        });
        self.toast(format!("The sound plays at {bpm:.1} BPM and is now {beats} beats long"));
    }

    pub fn clip_view(&self, id: ClipId) -> Option<Element<'_, Message>> {
        let c = colors();
        let project = self.project();
        let clip = project.clips.iter().find(|c| c.id == id)?;
        let ClipSource::Audio { sample, track, sound, .. } = clip.source else { return None };
        let (name, color) = self.source_name(clip.source);
        let tracks: Vec<Named<TrackId>> = project.tracks.iter().map(|t| Named(t.id, t.name.clone())).collect();
        let chosen = tracks.iter().find(|t| t.0 == track).cloned();
        let busy = if self.stretching.iter().any(|key| key.0 == sample) { "Stretching" } else { "" };
        let head = row![
            label(name, 15.0, c.text),
            label("Audio clip", TEXT, c.muted),
            label(busy, SMALL, c.accent),
            space::horizontal(),
            label("Mixer track", SMALL, c.muted),
            choose(tracks, chosen, 170, move |t| Message::RouteClip(id, t.0)),
            text_button("Fit to the tempo", Look::Raised, Some(Message::FindTempo(id, true))),
            text_button("Song takes its tempo", Look::Raised, Some(Message::FindTempo(id, false))),
            text_button("Edit the sound", Look::Raised, Some(Message::Editor(EditorAct::Open(sample)))),
            icon_button("trash", "Delete the clip", Look::Plain, Some(Message::Song(SongAct::Remove(id)))),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let total = self.samples.bank.get(&sample).map_or(0.0, |s| s.seconds());
        let rate = self.clip_playback(sample, &sound).time;
        let part = |ticks: f64| if total > 0.0 { (ticks / 960.0 * 60.0 / project.bpm * rate / total) as f32 } else { 0.0 };
        let (from, to) = (part(clip.offset as f64), part((clip.offset + clip.length) as f64));
        let (start, end) = if sound.reverse { (1.0 - to, 1.0 - from) } else { (from, to) };
        let wave: Element<Message> = match self.samples.peaks.get(&sample) {
            Some(peaks) => {
                let wave = Wave { peaks: peaks.clone(), start, end, cuts: Vec::new(), color };
                iced::widget::canvas::Canvas::new(wave).width(Length::Fill).height(90).into()
            }
            None => container(label(self.samples.missing.get(&sample).cloned().unwrap_or("Loading".into()), TEXT, c.muted))
                .center_x(Length::Fill)
                .padding(24)
                .style(theme::inset)
                .into(),
        };
        let shown = |spec: &&zeststepper_dsp::ParamSpec| spec.id != "speed" || sound.beats == 0;
        let cells = params::CLIP.iter().filter(shown).filter_map(|spec| {
            let target = params::target(ParamOwner::Clip(id), spec.id);
            let param = params::get(project, &self.controller.plugins, &target)?;
            Some(param_cell(target, param, color))
        });
        let body = column![
            column![wave, label(format!("{total:.2} s"), SMALL, c.muted)].spacing(4),
            row(cells).spacing(10).wrap().vertical_spacing(16),
        ]
        .spacing(16);
        let list = scrollable(container(body).padding(iced::Padding { right: 14.0, bottom: 14.0, ..Default::default() }).width(Length::Fill))
            .style(theme::scroll)
            .height(Length::Fill);
        Some(column![container(head).padding([8, 0]), list].spacing(4).padding([0, 12]).into())
    }
}
