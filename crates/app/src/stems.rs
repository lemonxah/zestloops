use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use iced::Task;
use zeststepper_audio::encode::installed;
use zeststepper_dsp::Sample;
use zeststepper_model::{ClipId, ClipSource, SampleId};

use crate::app::App;
use crate::bounce::write_sample;
use crate::files::blocking;
use crate::message::Message;
use crate::presets::file_name;

pub const PROGRAM: &str = "demucs";
const PARTS: [(&str, &str); 4] = [("drums", "Drums"), ("bass", "Bass"), ("vocals", "Vocals"), ("other", "Rest")];

pub type Parts = Vec<(&'static str, PathBuf)>;

pub fn is_possible() -> bool {
    installed(PROGRAM)
}

fn inside(folder: &Path) -> Option<PathBuf> {
    std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).find(|p| p.is_dir())
}

pub fn separate(program: &Path, sample: &Sample, folder: &Path, name: &str) -> Result<Parts, String> {
    let work = folder.join(format!(".parts-{}", std::process::id()));
    let result = run(program, sample, &work).and_then(|found| {
        let place = |(file, part): &(&str, &'static str)| {
            let to = (1..).map(|n| folder.join(format!("{name} {part}-{n:04}.wav"))).find(|p| !p.exists())?;
            std::fs::rename(found.join(format!("{file}.wav")), &to).ok()?;
            Some((*part, to))
        };
        let parts: Parts = PARTS.iter().filter_map(place).collect();
        if parts.is_empty() { Err(format!("{PROGRAM} wrote no files")) } else { Ok(parts) }
    });
    let _ = std::fs::remove_dir_all(&work);
    result
}

fn run(program: &Path, sample: &Sample, work: &Path) -> Result<PathBuf, String> {
    let source = write_sample(sample, work, "sound")?;
    let out = work.join("out");
    let mut command = Command::new(program);
    command.arg("--float32").arg("-o").arg(&out).arg(&source).stdin(Stdio::null()).stdout(Stdio::null());
    let done = command.output().map_err(|e| format!("{PROGRAM} could not be started: {e}"))?;
    if !done.status.success() {
        let text = String::from_utf8_lossy(&done.stderr);
        let last = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no reason given");
        return Err(format!("{PROGRAM} failed: {}", last.trim()));
    }
    inside(&out).and_then(|model| inside(&model)).ok_or(format!("{PROGRAM} wrote no files"))
}

impl App {
    pub fn separate(&mut self, id: ClipId) -> Task<Message> {
        self.separate_with(id, PROGRAM.into())
    }

    pub fn separate_with(&mut self, id: ClipId, program: PathBuf) -> Task<Message> {
        if self.is_separating {
            self.error("Another sound is still being separated");
            return Task::none();
        }
        let Some(clip) = self.project().clips.iter().find(|c| c.id == id).copied() else { return Task::none() };
        let ClipSource::Audio { sample, .. } = clip.source else { return Task::none() };
        let Some(sound) = self.samples.bank.get(&sample).cloned() else { return Task::none() };
        let (folder, name) = (self.recordings_folder(), file_name(&self.source_name(clip.source).0));
        self.is_separating = true;
        self.toast(format!("{PROGRAM} separates the sound. This can take minutes"));
        let work = move || separate(&program, &sound, &folder, &name).map(Arc::new);
        Task::perform(blocking(work), move |done| Message::Separated(id, done))
    }

    pub fn separated(&mut self, id: ClipId, done: Result<Arc<Parts>, String>) -> Task<Message> {
        self.is_separating = false;
        let parts = match done {
            Ok(parts) => parts,
            Err(message) => {
                self.error(message);
                return Task::none();
            }
        };
        let clips = self.edit("Separate a sound", |p| {
            let parts: Vec<(SampleId, &str)> = parts.iter().map(|(name, path)| (p.add_sample(path.clone()), *name)).collect();
            p.add_parts(id, &parts)
        });
        if clips.is_empty() {
            self.error("The clip of the separated sound is gone. The files are in the recordings folder");
        }
        self.song.selected = clips.into_iter().collect();
        self.load_samples(Default::default())
    }
}
