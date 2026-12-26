use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::flac::FlacFile;
use crate::wav::{Depth, WavFile, read_float};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Wav(Depth),
    FlacSixteen,
    FlacTwentyFour,
    Ogg,
    Opus,
    Mp3,
}

impl std::fmt::Display for Format {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Wav(depth) => write!(f, "WAV, {depth}"),
            Self::FlacSixteen => f.write_str("FLAC, 16 bit"),
            Self::FlacTwentyFour => f.write_str("FLAC, 24 bit"),
            Self::Ogg => f.write_str("Ogg Vorbis"),
            Self::Opus => f.write_str("Opus, 192 kbit/s"),
            Self::Mp3 => f.write_str("MP3, 320 kbit/s"),
        }
    }
}

pub fn installed(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|p| p.join(name).is_file()))
}

enum Writer {
    Wav(WavFile),
    Flac(Box<FlacFile>),
}

impl Writer {
    fn write(&mut self, left: &[f32], right: &[f32]) -> Result<(), String> {
        match self {
            Self::Wav(file) => file.write(left, right),
            Self::Flac(file) => file.write(left, right),
        }
    }

    fn finish(self) -> Result<(), String> {
        match self {
            Self::Wav(file) => file.finish(),
            Self::Flac(file) => file.finish(),
        }
    }
}

impl Format {
    const EVERY: [Self; 8] = [
        Self::Wav(Depth::Sixteen),
        Self::Wav(Depth::TwentyFour),
        Self::Wav(Depth::Float),
        Self::FlacSixteen,
        Self::FlacTwentyFour,
        Self::Ogg,
        Self::Opus,
        Self::Mp3,
    ];

    pub fn available() -> Vec<Self> {
        Self::EVERY.into_iter().filter(|f| f.program().is_some_and(|p| p.is_empty() || installed(p))).collect()
    }

    fn program(self) -> Option<&'static str> {
        match self {
            Self::Ogg | Self::Opus => Some("ffmpeg"),
            Self::Mp3 => Some(if installed("lame") { "lame" } else { "ffmpeg" }),
            _ => Some(""),
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Wav(_) => "wav",
            Self::FlacSixteen | Self::FlacTwentyFour => "flac",
            Self::Ogg => "ogg",
            Self::Opus => "opus",
            Self::Mp3 => "mp3",
        }
    }

    pub fn keeps_peaks(self) -> bool {
        self == Self::Wav(Depth::Float)
    }

    fn writer(self, path: &Path, rate: u32) -> Result<Writer, String> {
        match self {
            Self::Wav(depth) => WavFile::create(path, rate, depth).map(Writer::Wav),
            Self::FlacSixteen => FlacFile::create(path, rate, 16).map(|f| Writer::Flac(Box::new(f))),
            Self::FlacTwentyFour => FlacFile::create(path, rate, 24).map(|f| Writer::Flac(Box::new(f))),
            _ => WavFile::create(path, rate, Depth::TwentyFour).map(Writer::Wav),
        }
    }

    fn convert(self, from: &Path, to: &Path) -> Result<(), String> {
        let program = self.program().unwrap_or_default();
        let mut command = Command::new(program);
        if program == "lame" {
            command.args(["--silent", "-b", "320", "-h"]).arg(from).arg(to);
        } else {
            command.args(["-y", "-loglevel", "error", "-i"]).arg(from);
            match self {
                Self::Ogg => command.args(["-c:a", "libvorbis", "-q:a", "7"]),
                Self::Opus => command.args(["-c:a", "libopus", "-b:a", "192k"]),
                _ => command.args(["-c:a", "libmp3lame", "-b:a", "320k"]),
            };
            command.arg(to);
        }
        let done = command.stdin(Stdio::null()).output().map_err(|e| format!("{program} could not be started: {e}"))?;
        if done.status.success() {
            return Ok(());
        }
        let text = String::from_utf8_lossy(&done.stderr);
        Err(format!("{program} failed: {}", text.trim().lines().last().unwrap_or("no message")))
    }

    pub fn encode(self, from: &Path, to: &Path, gain: f32) -> Result<(), String> {
        let is_plain = self.program() == Some("");
        let extension = if is_plain { self.extension() } else { "wav" };
        let part = to.with_file_name(format!(
            ".{}.part.{extension}",
            to.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default()
        ));
        let result = self.encode_through(from, to, gain, &part, is_plain);
        if result.is_err() || !is_plain {
            let _ = std::fs::remove_file(&part);
        }
        result
    }

    fn encode_through(self, from: &Path, to: &Path, gain: f32, part: &PathBuf, is_plain: bool) -> Result<(), String> {
        let mut writer = None;
        read_float(from, &mut |rate, left, right| {
            let file = match &mut writer {
                Some(file) => file,
                None => writer.insert(self.writer(part, rate)?),
            };
            let scale = |side: &[f32]| side.iter().map(|x| x * gain).collect::<Vec<f32>>();
            file.write(&scale(left), &scale(right))
        })?;
        writer.ok_or("there is no sound to write")?.finish()?;
        if is_plain { std::fs::rename(part, to).map_err(|e| e.to_string()) } else { self.convert(part, to) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_that_is_available_can_be_read_back() {
        let folder = std::env::temp_dir().join(format!("zeststepper-encode-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.05).sin() * 0.25).collect();
        let from = folder.join("from.wav");
        crate::wav::write_all(&from, &tone, &tone, 48_000, Depth::Float).unwrap();
        for format in Format::available() {
            let to = folder.join(format!("to {format:?}.{}", format.extension()));
            format.encode(&from, &to, 2.0).unwrap_or_else(|e| panic!("{format}: {e}"));
            if format == Format::Opus {
                assert!(std::fs::metadata(&to).unwrap().len() > 1000);
                continue;
            }
            let back = crate::sample_file::load(&to).unwrap_or_else(|e| panic!("{format}: {e}"));
            let peak = back.left[10_000..20_000].iter().fold(0.0f32, |a, x| a.max(x.abs()));
            assert!((peak - 0.5).abs() < 0.03 && back.left.len().abs_diff(48_000) < 4000, "{format}: {peak} {}", back.left.len());
        }
        let left: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().contains(".part")).collect();
        assert!(left.is_empty(), "{left:?}");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
