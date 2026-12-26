use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use iced::Task;
use zeststepper_audio::wav::{Depth, WavFile};
use zeststepper_audio::{Format, sample_file};
use zeststepper_dsp::analysis::{Loudness, Reading};
use zeststepper_engine::plugins::apply_notice;
use zeststepper_engine::render::{self, Output};
use zeststepper_engine::shared::AtomicF32;
use zeststepper_engine::plugins::PluginNotice;
use zeststepper_engine::{PlayMode, SampleBank};
use zeststepper_model::file::{self, EXTENSION, SampleData};
use zeststepper_model::dawproject::{self, Imported, SoundFile};
use zeststepper_model::midi_file::{self, MidiSong, Part};
use zeststepper_model::{Device, History, Project, SampleId, TrackId};

use crate::app::App;
use crate::dialogs::{Dialog, ExportForm, Job};
use crate::message::{After, DeviceChoice, ExportAct, Level, Message, What};
use crate::samples::Samples;
use crate::settings;

const STATE_WAIT: Duration = Duration::from_secs(3);
const LONGEST_TAIL: f32 = 20.0;

pub async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(work).await {
        Ok(value) => value,
        Err(e) => std::panic::resume_unwind(e.into_panic()),
    }
}

fn dialog(title: &'static str, folder: Option<PathBuf>) -> rfd::AsyncFileDialog {
    let dialog = rfd::AsyncFileDialog::new().set_title(title);
    match folder {
        Some(folder) => dialog.set_directory(folder),
        None => dialog,
    }
}

async fn pick_file(folder: Option<PathBuf>, title: &'static str, name: &'static str, extensions: &'static [&'static str]) -> Option<PathBuf> {
    dialog(title, folder).add_filter(name, extensions).pick_file().await.map(|f| f.path().to_path_buf())
}

pub async fn pick_files(title: &'static str, name: &'static str, extensions: &'static [&'static str]) -> Vec<PathBuf> {
    let files = dialog(title, None).add_filter(name, extensions).pick_files().await;
    files.into_iter().flatten().map(|f| f.path().to_path_buf()).collect()
}

pub fn with_ending(path: PathBuf, extension: &str) -> PathBuf {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)) {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(format!(".{extension}"));
    name.into()
}

async fn save_file(folder: Option<PathBuf>, title: &'static str, name: &'static str, extension: &'static str, file: String) -> Option<PathBuf> {
    let (mut folder, mut file) = (folder, file);
    loop {
        let dialog = dialog(title, folder).add_filter(name, &[extension]).set_file_name(file);
        let chosen = dialog.save_file().await?.path().to_path_buf();
        let path = with_ending(chosen.clone(), extension);
        if path == chosen || !path.exists() {
            return Some(path);
        }
        file = path.file_name()?.to_string_lossy().into_owned();
        folder = path.parent().map(Path::to_path_buf);
    }
}

pub async fn pick_folder(title: &'static str) -> Option<PathBuf> {
    rfd::AsyncFileDialog::new().set_title(title).pick_folder().await.map(|f| f.path().to_path_buf())
}

fn write_project(project: &Project, path: &Path, data: &HashMap<SampleId, Arc<Vec<u8>>>) -> Result<(), String> {
    file::back_up(path).map_err(|e| format!("The old version could not be kept: {e}"))?;
    file::save(project, path, |id| data.get(&id).map(|d| d.to_vec())).map_err(|e| e.to_string())
}

pub struct ExportJob {
    pub project: Arc<Project>,
    pub samples: SampleBank,
    pub mode: PlayMode,
    pub start: f64,
    pub path: PathBuf,
    pub rate: u32,
    pub format: Format,
    pub level: Level,
    pub stems: bool,
    pub job: Job,
}

fn stem_path(path: &Path, number: usize, name: &str, extension: &str) -> PathBuf {
    let clean: String = name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!("{stem} - {number:02} {}.{extension}", clean.trim()))
}

pub fn looped(project: &Project) -> Option<(Project, f64)> {
    let (from, to) = project.loop_region?;
    let mut part = project.clone();
    part.clips.retain(|c| c.start < to && c.end() > from);
    for clip in &mut part.clips {
        clip.length = clip.length.min(to - clip.start);
    }
    part.loop_region = None;
    Some((part, from as f64))
}

fn gain_for(level: Level, reading: &Reading) -> f32 {
    let decibels = match level {
        Level::AsMixed => 0.0,
        Level::Peak => -1.0 - reading.peak,
        Level::Loudness(_) if reading.whole <= -90.0 => 0.0,
        Level::Loudness(lufs) => (lufs as f32 - reading.whole).min(-1.0 - reading.peak),
    };
    if reading.peak <= -90.0 { 1.0 } else { 10f32.powf(decibels / 20.0) }
}

pub fn export(job: ExportJob) -> Result<String, String> {
    let ExportJob { project, samples, mode, start, path, rate, format, level, stems, job } = job;
    let hidden = |path: &Path| path.with_file_name(format!(".{}.mix", path.file_name().unwrap_or_default().to_string_lossy()));
    let part = hidden(&path);
    let mut mix = WavFile::create(&part, rate, Depth::Float)?;
    let mut loudness = Loudness::new(rate as f32);
    let mut files: HashMap<TrackId, (PathBuf, WavFile)> = HashMap::new();
    if stems {
        for (number, track) in project.tracks.iter().enumerate().skip(1) {
            let path = stem_path(&path, number, &track.name, format.extension());
            files.insert(track.id, (path.clone(), WavFile::create(&hidden(&path), rate, Depth::Float)?));
        }
    }
    let settings =
        render::Settings { rate: rate as f32, mode, start, longest_tail: LONGEST_TAIL, stems: files.keys().copied().collect() };
    let result = render::render(
        &project,
        &samples,
        &settings,
        zeststepper_link::host_program(),
        &mut |done| {
            job.progress.store(done.clamp(0.0, 1.0) * 0.9);
            !job.cancel.load(Ordering::Relaxed)
        },
        &mut |Output { track, left, right }| match track {
            None => {
                left.iter().zip(right).for_each(|(l, r)| loudness.push(*l, *r));
                mix.write(left, right)
            }
            Some(id) => files.get_mut(&id).map_or(Ok(()), |(_, file)| file.write(left, right)),
        },
    );
    if let Err(message) = result {
        drop(mix);
        let _ = std::fs::remove_file(&part);
        for (path, file) in files.into_values() {
            drop(file);
            let _ = std::fs::remove_file(hidden(&path));
        }
        return Err(message);
    }
    let reading = loudness.reading();
    let gain = gain_for(level, &reading);
    let count = files.len();
    let mut written = mix.finish().and_then(|()| format.encode(&part, &path, gain));
    let _ = std::fs::remove_file(&part);
    for (path, file) in files.into_values() {
        let from = hidden(&path);
        written = written.and_then(|()| file.finish()).and_then(|()| format.encode(&from, &path, 1.0));
        let _ = std::fs::remove_file(from);
    }
    written?;
    let change = 20.0 * gain.log10();
    let extra = if count > 0 { format!(" and {count} track files") } else { String::new() };
    let warning = if reading.peak + change > 0.0 && !format.keeps_peaks() { ". The mix is louder than 0 dB and was cut off" } else { "" };
    let loud = if reading.whole > -90.0 { format!(", {:.1} LUFS", reading.whole + change) } else { String::new() };
    Ok(format!("Wrote {}{extra}, peak {:.1} dB{loud}{warning}", path.display(), reading.peak + change))
}

const BAND: [&str; 4] = ["Drums", "Bass", "Piano", "Strings"];

impl App {
    pub fn plugin_notices(&mut self, notices: Vec<PluginNotice>) {
        let reloads = notices.iter().any(|n| !matches!(n, PluginNotice::Window { .. }));
        for notice in notices {
            match &notice {
                PluginNotice::Failed { name, message, .. } => self.error(format!("{name}: {message}")),
                PluginNotice::Parameter { owner, index, value } => {
                    self.plugin_moved(*owner, *index, *value);
                    self.history.amend(|project| apply_notice(project, &notice));
                }
                PluginNotice::State { .. } => {
                    self.history.amend(|project| apply_notice(project, &notice));
                }
                PluginNotice::Changed(_) | PluginNotice::Window { .. } => {}
            }
        }
        if reloads {
            self.sync();
        }
    }

    pub fn save_plugin_states(&mut self) {
        let notices = self.controller.plugins.save_states(None, STATE_WAIT);
        self.plugin_notices(notices);
    }

    pub fn unless_unsaved(&mut self, after: After) -> Task<Message> {
        if self.history.is_changed() {
            self.dialog = Some(Dialog::Unsaved(after));
            return Task::none();
        }
        self.go_on(after)
    }

    pub fn go_on(&mut self, after: After) -> Task<Message> {
        self.dialog = None;
        match after {
            After::Close => {
                self.settings_changed();
                if !self.options.isolated {
                    let _ = std::fs::remove_file(settings::autosave_path());
                }
                self.leave_surface();
                iced::exit()
            }
            After::New => self.replace_project(Project::starter(), None, SampleData::new()),
            After::From(path) => self.load_copy(path),
            After::Band => match self.zestkeys_band() {
                Some(project) => self.replace_project(project, None, SampleData::new()),
                None => Task::none(),
            },
            After::Open(path) => self.load_path(path),
        }
    }

    fn own_folder(&self) -> Option<PathBuf> {
        let files = self.path.iter().chain(&self.settings.recent);
        files.filter_map(|f| f.parent()).find(|f| f.is_dir()).map(Path::to_path_buf).or_else(std::env::home_dir)
    }

    pub fn choose_project(&self) -> Task<Message> {
        let kinds = &[EXTENSION, dawproject::EXTENSION, "mid", "midi"];
        Task::perform(pick_file(self.own_folder(), "Open a project", "ZestStepper project", kinds), |path| path.map_or(Message::Nothing, Message::OpenPath))
    }

    pub fn open_any(&mut self, path: PathBuf) -> Task<Message> {
        let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        match extension.as_str() {
            "mid" | "midi" => {
                self.import_midi(&path);
                Task::none()
            }
            _ => self.unless_unsaved(After::Open(path)),
        }
    }

    fn load_copy(&mut self, path: PathBuf) -> Task<Message> {
        let from = path.clone();
        Task::perform(blocking(move || file::load(&from).map(Box::new).map_err(|e| e.to_string())), move |result| {
            Message::OpenedCopy(path.clone(), result)
        })
    }

    pub fn opened_copy(&mut self, path: PathBuf, result: Result<Box<(Project, SampleData)>, String>) -> Task<Message> {
        match result {
            Ok(loaded) => self.replace_project(loaded.0, None, loaded.1),
            Err(message) => {
                self.error(format!("{} could not be opened: {message}", path.display()));
                Task::none()
            }
        }
    }

    pub fn zestkeys_band(&self) -> Option<Project> {
        let mut project = Project::empty();
        for name in BAND {
            let known = |e: &&zest_host_ipc::CatalogEntry| zeststepper_link::is_zestkeys(e) && e.name.ends_with(name);
            let Some(entry) = self.catalog.iter().find(known) else { continue };
            let (_, device) = self.device_of(&DeviceChoice::Plugin(entry.key.clone()))?;
            let (channel, track) = (project.add_channel(name, device), project.add_track(name));
            if let Some(channel) = project.channel_mut(channel) {
                channel.track = track;
            }
        }
        (!project.channels.is_empty()).then_some(project)
    }

    pub fn templates_folder(&self) -> PathBuf {
        self.own.as_ref().map_or_else(settings::templates_dir, |own| own.join("templates"))
    }

    pub fn templates(&self) -> Vec<PathBuf> {
        let files = std::fs::read_dir(self.templates_folder()).into_iter().flatten().flatten().map(|f| f.path());
        let mut files: Vec<PathBuf> = files.filter(|p| p.extension().is_some_and(|e| e == EXTENSION)).collect();
        files.sort();
        files
    }

    pub fn save_template(&mut self, name: &str) {
        let name = crate::presets::file_name(name);
        if name.is_empty() {
            return;
        }
        self.save_plugin_states();
        let folder = self.templates_folder();
        let path = folder.join(format!("{name}.{EXTENSION}"));
        let data = &self.samples.data;
        let result = std::fs::create_dir_all(&folder).map_err(|e| e.to_string()).and_then(|()| {
            file::save(self.project(), &path, |id| data.get(&id).map(|d| d.to_vec())).map_err(|e| e.to_string())
        });
        match result {
            Ok(()) => self.toast(format!("Saved the template {name}")),
            Err(e) => self.error(format!("The template could not be saved: {e}")),
        }
    }

    pub fn versions(&self) -> Vec<(u32, PathBuf)> {
        let Some(folder) = self.path.as_ref().map(|p| p.with_extension("backups")) else { return Vec::new() };
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path());
        let number = |path: PathBuf| Some((path.file_stem()?.to_str()?.parse().ok()?, path));
        let mut found: Vec<(u32, PathBuf)> = files.filter_map(number).collect();
        found.sort_by_key(|f| std::cmp::Reverse(f.0));
        found
    }

    fn load_path(&mut self, path: PathBuf) -> Task<Message> {
        let from = path.clone();
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(dawproject::EXTENSION)) {
            return Task::perform(blocking(move || dawproject::read(&from).map(Box::new).map_err(|e| e.to_string())), move |result| {
                Message::SongImported(path.clone(), result)
            });
        }
        Task::perform(blocking(move || file::load(&from).map(Box::new).map_err(|e| e.to_string())), move |result| {
            Message::Opened(path.clone(), result)
        })
    }

    pub fn opened(&mut self, path: PathBuf, result: Result<Box<(Project, SampleData)>, String>) -> Task<Message> {
        match result {
            Ok(loaded) => {
                let (project, data) = *loaded;
                let recovered = path == settings::autosave_path();
                if !recovered {
                    self.settings.add_recent(&path);
                    self.settings_changed();
                }
                let task = self.replace_project(project, (!recovered).then_some(path), data);
                if recovered {
                    self.history.mark_saved_at(u64::MAX);
                }
                task
            }
            Err(message) => {
                self.error(format!("{} could not be opened: {message}", path.display()));
                Task::none()
            }
        }
    }

    pub fn replace_project(&mut self, project: Project, path: Option<PathBuf>, data: SampleData) -> Task<Message> {
        self.audio_takes.clear();
        let _ = self.stop();
        self.controller.send(zeststepper_engine::engine::Message::Seek(0.0));
        self.controller.plugins.clear();
        self.samples = Samples::default();
        self.placing.clear();
        self.history = History::new(project);
        self.path = path;
        self.autosaved = (Instant::now(), 0);
        self.pattern = self.project().patterns[0].id;
        self.channel = self.project().channels.first().map(|c| c.id);
        self.track = self.project().master().id;
        self.slot = None;
        self.song_mode = !self.project().clips.is_empty();
        self.programs.clear();
        self.moves.clear();
        self.bay_sessions.offers = self.project().bay_session.is_some();
        self.ask_sessions();
        self.notes = Default::default();
        self.song = crate::song::SongView::new(zeststepper_model::ClipSource::Pattern(self.pattern));
        self.after_edit();
        self.show_notes();
        self.choose_live();
        self.send_tempo();
        self.load_samples(data)
    }

    pub fn save(&mut self) -> Task<Message> {
        match self.path.clone() {
            Some(path) => self.save_to(path),
            None => self.save_as(),
        }
    }

    pub fn save_as(&mut self) -> Task<Message> {
        let name = format!("{}.{EXTENSION}", self.project_name());
        Task::perform(save_file(self.own_folder(), "Save the project", "ZestStepper project", EXTENSION, name), Message::SaveTo)
    }

    pub fn save_to(&mut self, path: PathBuf) -> Task<Message> {
        self.save_plugin_states();
        let (project, data, revision) = (self.project().clone(), self.samples.data.clone(), self.history.revision());
        let to = path.clone();
        let work = move || write_project(&project, &to, &data).map(|()| revision);
        Task::perform(blocking(work), move |result| Message::Saved(path.clone(), result))
    }

    pub fn saved(&mut self, path: PathBuf, result: Result<u64, String>) -> Task<Message> {
        match result {
            Ok(revision) => {
                self.history.mark_saved_at(revision);
                self.toast(format!("Saved {}", path.display()));
                self.settings.add_recent(&path);
                self.path = Some(path);
                self.settings_changed();
                if let Some(after) = self.after_save.take() {
                    return self.go_on(after);
                }
            }
            Err(message) => {
                self.after_save = None;
                self.error(format!("The project was not saved: {message}"));
            }
        }
        Task::none()
    }

    pub fn autosave(&mut self) -> Task<Message> {
        let (last, revision) = self.autosaved;
        let every = Duration::from_secs(self.settings.autosave_minutes as u64 * 60);
        let now = self.history.revision();
        if self.options.isolated || every.is_zero() || now == revision || !self.history.is_changed() || last.elapsed() < every {
            return Task::none();
        }
        self.autosaved = (Instant::now(), now);
        let (project, data) = (self.project().clone(), self.samples.data.clone());
        Task::perform(
            blocking(move || {
                let path = settings::autosave_path();
                let made = std::fs::create_dir_all(settings::state_dir()).map_err(|e| e.to_string());
                made.and_then(|()| {
                    file::save(&project, &path, |id| data.get(&id).map(|d| d.to_vec())).map_err(|e| e.to_string())
                })
            }),
            |result| {
                if let Err(e) = result {
                    log::warn!("The project could not be saved automatically: {e}");
                }
                Message::Nothing
            },
        )
    }

    pub fn settings_changed(&self) {
        if !self.options.isolated {
            self.settings.save();
        }
    }

    pub fn show_export(&mut self) {
        let song = self.song_mode && !self.project().clips.is_empty();
        let what = if song { What::Song } else { What::Pattern };
        let format = Format::Wav(Depth::TwentyFour);
        self.dialog =
            Some(Dialog::Export(ExportForm { what, format, level: Level::AsMixed, rate: 48_000, stems: false, job: None }));
    }

    pub fn export_act(&mut self, act: ExportAct) -> Task<Message> {
        let name = self.project_name();
        let Some(Dialog::Export(form)) = &mut self.dialog else { return Task::none() };
        match act {
            ExportAct::What(what) => form.what = what,
            ExportAct::Format(format) => form.format = format,
            ExportAct::Level(level) => form.level = level,
            ExportAct::Rate(rate) => form.rate = rate,
            ExportAct::Stems(on) => form.stems = on,
            ExportAct::Start => {
                let extension = form.format.extension();
                return Task::perform(save_file(self.own_folder(), "Export", "Sound", extension, format!("{name}.{extension}")), |path| {
                    Message::Export(ExportAct::To(path))
                });
            }
            ExportAct::To(None) => {}
            ExportAct::To(Some(path)) => {
                let job = Job { progress: Arc::new(AtomicF32::default()), cancel: Arc::new(AtomicBool::new(false)) };
                form.job = Some(job.clone());
                let (rate, format, level, stems, what) = (form.rate, form.format, form.level, form.stems, form.what);
                self.save_plugin_states();
                let mode = if what == What::Pattern { PlayMode::Pattern(self.pattern) } else { PlayMode::Song };
                let samples = self.samples.bank.clone();
                let part = if what == What::Loop { looped(self.project()) } else { None };
                let (project, start) = part.map_or_else(|| (self.project().clone(), 0.0), |(p, from)| (Arc::new(p), from));
                let work = ExportJob { project, samples, mode, start, path, rate, format, level, stems, job };
                return Task::perform(blocking(move || export(work)), Message::Exported);
            }
            ExportAct::Cancel => {
                if let Some(job) = &form.job {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            }
        }
        Task::none()
    }

    pub fn exported(&mut self, result: Result<String, String>) {
        self.dialog = None;
        match result {
            Ok(text) => self.toast(text),
            Err(text) if text == "Cancelled" => self.toast("The export was cancelled"),
            Err(text) => self.error(format!("Nothing was exported: {text}")),
        }
    }

    pub fn pick_midi(&self) -> Task<Message> {
        Task::perform(pick_file(self.own_folder(), "Import MIDI", "MIDI file", &["mid", "midi"]), |path| {
            path.map_or(Message::Nothing, Message::ImportMidiFile)
        })
    }

    pub fn import_midi(&mut self, path: &Path) {
        let song = std::fs::read(path).map_err(|e| e.to_string()).and_then(|data| midi_file::read(&data));
        let song = match song {
            Ok(song) if song.parts.is_empty() => return self.error("The MIDI file has no notes in it"),
            Ok(song) => song,
            Err(e) => return self.error(format!("{} could not be read: {e}", path.display())),
        };
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let count = song.parts.len();
        let pattern = self.edit("Import MIDI", |project| {
            let pattern = project.add_pattern();
            if let Some(p) = project.pattern_mut(pattern) {
                p.name = name;
            }
            if let Some(bpm) = song.bpm {
                project.bpm = bpm.clamp(zeststepper_model::time::MIN_BPM, zeststepper_model::time::MAX_BPM);
            }
            for part in song.parts {
                let drums = part.channel == 9;
                let device = if drums { "drum" } else { "synth" };
                let track = project.add_track(&part.name);
                let channel = project.add_channel(&part.name, Device::built_in(device));
                if let Some(c) = project.channel_mut(channel) {
                    c.track = track;
                }
                project.set_notes(pattern, channel, part.notes);
            }
            pattern
        });
        self.pattern = pattern;
        self.song.brush = zeststepper_model::ClipSource::Pattern(pattern);
        self.send_tempo();
        self.sync();
        self.toast(format!("Imported {count} parts"));
    }

    pub fn song_imported(&mut self, path: PathBuf, result: Result<Box<Imported>, String>) -> Task<Message> {
        let Imported { mut project, samples, left_out } = match result {
            Ok(imported) => *imported,
            Err(e) => {
                self.error(format!("{} could not be opened: {e}", path.display()));
                return Task::none();
            }
        };
        let missing = self.find_plugins(&mut project);
        let task = self.replace_project(project, None, samples);
        self.toast(format!("Imported {}", path.display()));
        if !left_out.is_empty() {
            self.toast(format!("Not imported: {}", left_out.join(", ")));
        }
        if !missing.is_empty() {
            self.error(format!("Not installed: {}", missing.join(", ")));
        }
        task
    }

    fn find_plugins(&self, project: &mut Project) -> Vec<String> {
        let mut missing = Vec::new();
        let slots = project.tracks.iter_mut().flat_map(|t| &mut t.slots).map(|s| &mut s.device);
        let mut find = |device: &mut Device| {
            let Device::Plugin(plugin) = device else { return };
            let id = |uri: &str| uri.split('#').next().unwrap_or_default().to_lowercase();
            let same = |e: &&zest_host_ipc::CatalogEntry| {
                e.key.format == plugin.format && (id(&e.key.uri) == id(&plugin.uri) || plugin.format == "VST2" && e.name == plugin.name)
            };
            match self.catalog.iter().find(same) {
                Some(entry) => {
                    plugin.uri = entry.key.uri.clone();
                    plugin.info = entry.info.clone().into();
                }
                None if !missing.contains(&plugin.name) => missing.push(plugin.name.clone()),
                None => {}
            }
        };
        project.channels.iter_mut().map(|c| &mut c.device).chain(slots).for_each(|d| d.each_mut(&mut find));
        missing
    }

    pub fn pick_song_export(&self) -> Task<Message> {
        let name = self.path.as_ref().and_then(|p| p.file_stem()).map_or("Song".into(), |n| n.to_string_lossy().into_owned());
        let name = format!("{name}.{}", dawproject::EXTENSION);
        Task::perform(save_file(self.own_folder(), "Export the song as DAWproject", "DAWproject", dawproject::EXTENSION, name), Message::ExportSongTo)
    }

    pub fn export_song(&mut self, path: PathBuf) -> Task<Message> {
        self.save_plugin_states();
        let project = self.history.project().clone();
        let (data, bank) = (self.samples.data.clone(), self.samples.bank.clone());
        let work = move || {
            let sound = |id: SampleId| {
                let sample = bank.get(&id)?;
                let channels = if sample.right.is_some() { 2 } else { 1 };
                let seconds = sample.len() as f64 / sample.rate as f64;
                Some(SoundFile { data: data.get(&id)?.to_vec(), seconds, rate: sample.rate as u32, channels })
            };
            let left_out = dawproject::write(&project, &path, sound).map_err(|e| format!("{} could not be written: {e}", path.display()))?;
            let note = if left_out.is_empty() { String::new() } else { format!(". Not in the file: {}", left_out.join(", ")) };
            Ok(format!("Wrote {}{note}", path.display()))
        };
        Task::perform(blocking(work), Message::SongExported)
    }

    pub fn pick_midi_export(&self) -> Task<Message> {
        let name = format!("{}.mid", self.current_pattern().name);
        Task::perform(save_file(self.own_folder(), "Export the pattern as MIDI", "MIDI file", "mid", name), Message::ExportMidiTo)
    }

    pub fn export_midi(&mut self, path: &Path) {
        let project = self.project();
        let pattern = self.current_pattern();
        let parts = project.channels.iter().filter(|c| !pattern.played(c.id).is_empty()).enumerate().map(|(i, c)| {
            Part { name: c.name.clone(), channel: (i % 16) as u8, notes: pattern.played(c.id) }
        });
        let song = MidiSong { bpm: Some(project.bpm), parts: parts.collect() };
        match std::fs::write(path, midi_file::write(&song)) {
            Ok(()) => self.toast(format!("Wrote {}", path.display())),
            Err(e) => self.error(format!("{} could not be written: {e}", path.display())),
        }
    }

    pub fn dropped(&mut self, path: PathBuf) -> Task<Message> {
        let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if extension == EXTENSION || extension == dawproject::EXTENSION || extension.starts_with("mid") {
            return self.open_any(path);
        }
        if sample_file::is_sample(&path) || sample_file::is_font(&path) {
            return self.add_sample_channel(path);
        }
        self.error(format!("{} is not a sound, a MIDI file or a project", path.display()));
        Task::none()
    }

    pub fn recordings_folder(&self) -> PathBuf {
        self.own.as_ref().map_or_else(settings::recordings_dir, |own| own.join("recordings"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stem_files_get_safe_names() {
        let path = stem_path(Path::new("/tmp/My song.wav"), 3, "Kick/Snare: 1", "wav");
        assert_eq!(path, Path::new("/tmp/My song - 03 Kick_Snare_ 1.wav"));
    }
}
