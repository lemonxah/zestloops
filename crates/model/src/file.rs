use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::project::{FORMAT_VERSION, Project, SampleId};

pub const EXTENSION: &str = "zestloops";
const MANIFEST: &str = "project.json";
const BACKUPS: usize = 10;

pub type SampleData = HashMap<SampleId, Vec<u8>>;

#[derive(Debug)]
pub enum FileError {
    Io(std::io::Error),
    Damaged(String),
    TooNew(u32),
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Damaged(what) => write!(f, "The project file is damaged: {what}"),
            Self::TooNew(version) => {
                write!(f, "The project was saved by a newer version (file format {version}, this version reads up to {FORMAT_VERSION})")
            }
        }
    }
}

impl std::error::Error for FileError {}

impl From<std::io::Error> for FileError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<zip::result::ZipError> for FileError {
    fn from(e: zip::result::ZipError) -> Self {
        match e {
            zip::result::ZipError::Io(e) => Self::Io(e),
            other => Self::Damaged(other.to_string()),
        }
    }
}

fn entry_name(id: SampleId, path: &Path) -> String {
    let name: String = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' })
        .collect();
    format!("samples/{}-{name}", id.0)
}

pub fn save(
    project: &Project,
    path: &Path,
    read_sample: impl Fn(SampleId) -> Option<Vec<u8>>,
) -> Result<(), FileError> {
    let mut project = project.clone();
    project.format_version = FORMAT_VERSION;
    let used = project.used_samples();
    project.samples.retain(|s| used.contains(&s.id));
    let temporary = path.with_extension(format!("{EXTENSION}.part"));
    let written = write_archive(&mut project, &temporary, read_sample);
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(e);
    }
    std::fs::rename(&temporary, path)?;
    Ok(())
}

fn write_archive(
    project: &mut Project,
    path: &Path,
    read_sample: impl Fn(SampleId) -> Option<Vec<u8>>,
) -> Result<(), FileError> {
    let mut zip = ZipWriter::new(BufWriter::new(File::create(path)?));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored).large_file(true);
    for sample in &mut project.samples {
        sample.embedded = None;
        if let Some(data) = read_sample(sample.id) {
            let name = entry_name(sample.id, &sample.path);
            zip.start_file(&name, stored)?;
            zip.write_all(&data)?;
            sample.embedded = Some(name);
        }
    }
    let manifest = serde_json::to_vec_pretty(&project).map_err(|e| FileError::Damaged(e.to_string()))?;
    zip.start_file(MANIFEST, SimpleFileOptions::default().compression_method(CompressionMethod::Deflated))?;
    zip.write_all(&manifest)?;
    let file = zip.finish()?.into_inner().map_err(|e| e.into_error())?;
    file.sync_all()?;
    Ok(())
}

pub fn load(path: &Path) -> Result<(Project, SampleData), FileError> {
    let mut zip = ZipArchive::new(BufReader::new(File::open(path)?))?;
    let mut manifest = String::new();
    zip.by_name(MANIFEST)?.read_to_string(&mut manifest)?;
    let value: serde_json::Value = serde_json::from_str(&manifest).map_err(|e| FileError::Damaged(e.to_string()))?;
    let version = value.get("format_version").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
    if version > FORMAT_VERSION {
        return Err(FileError::TooNew(version));
    }
    let mut project: Project = serde_json::from_value(value).map_err(|e| FileError::Damaged(e.to_string()))?;
    project.repair();
    let mut samples = SampleData::new();
    for sample in &project.samples {
        if let Some(name) = &sample.embedded
            && let Ok(mut entry) = zip.by_name(name)
        {
            let mut data = Vec::new();
            entry.read_to_end(&mut data)?;
            samples.insert(sample.id, data);
        }
    }
    Ok((project, samples))
}

pub fn back_up(path: &Path) -> std::io::Result<Option<PathBuf>> {
    if !path.is_file() {
        return Ok(None);
    }
    let folder = path.with_extension("backups");
    std::fs::create_dir_all(&folder)?;
    let mut numbers: Vec<u32> = std::fs::read_dir(&folder)?
        .flatten()
        .filter_map(|e| e.path().file_stem()?.to_str()?.parse().ok())
        .collect();
    numbers.sort_unstable();
    let next = numbers.last().map_or(1, |n| n + 1);
    let file = |n: u32| folder.join(format!("{n}.{EXTENSION}"));
    std::fs::copy(path, file(next))?;
    let extra = (numbers.len() + 1).saturating_sub(BACKUPS);
    for &old in numbers.iter().take(extra) {
        std::fs::remove_file(file(old))?;
    }
    Ok(Some(file(next)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Device;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zestloops-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_project_comes_back_with_its_samples() {
        let dir = folder("roundtrip");
        let path = dir.join("song.zestloops");
        let mut project = Project::starter();
        let used = project.add_sample("/sounds/kick & snare.wav".into());
        let unused = project.add_sample("/sounds/unused.wav".into());
        project.add_channel("Kick", Device::sampler(used));
        project.toggle_step(project.patterns[0].id, project.channels[0].id, 3, true);
        save(&project, &path, |_| Some(vec![1, 2, 3])).unwrap();
        let (loaded, samples) = load(&path).unwrap();
        assert_eq!(loaded.patterns, project.patterns);
        assert_eq!(loaded.channels, project.channels);
        assert_eq!(samples.get(&used), Some(&vec![1, 2, 3]));
        assert!(loaded.sample(unused).is_none());
        assert!(!path.with_extension("zestloops.part").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_save_leaves_the_old_file_alone() {
        let dir = folder("failed");
        let path = dir.join("missing").join("song.zestloops");
        assert!(save(&Project::empty(), &path, |_| None).is_err());
        let damaged = dir.join("damaged.zestloops");
        std::fs::write(&damaged, "not a project").unwrap();
        assert!(matches!(load(&damaged), Err(FileError::Damaged(_))));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_from_a_newer_version_is_refused() {
        let dir = folder("newer");
        let path = dir.join("song.zestloops");
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        zip.start_file(MANIFEST, SimpleFileOptions::default()).unwrap();
        zip.write_all(br#"{"format_version": 99}"#).unwrap();
        zip.finish().unwrap();
        assert!(matches!(load(&path), Err(FileError::TooNew(99))));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn backups_are_numbered_and_limited() {
        let dir = folder("backups");
        let path = dir.join("song.zestloops");
        assert_eq!(back_up(&path).unwrap(), None);
        for i in 0..BACKUPS + 3 {
            std::fs::write(&path, i.to_string()).unwrap();
            back_up(&path).unwrap();
        }
        let kept: Vec<_> = std::fs::read_dir(dir.join("song.backups")).unwrap().flatten().collect();
        assert_eq!(kept.len(), BACKUPS);
        let newest = dir.join("song.backups").join(format!("{}.zestloops", BACKUPS + 3));
        assert_eq!(std::fs::read_to_string(newest).unwrap(), (BACKUPS + 2).to_string());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
