use std::io::Cursor;
use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

pub const EXTENSIONS: &[&str] = &["wav", "flac", "ogg", "oga", "mp3", "aif", "aiff", "m4a", "aac", "caf"];
pub const FONTS: &[&str] = &["sf2", "sf3", "sfz"];
const LONGEST: usize = 48_000 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Decoded {
    pub left: Vec<f32>,
    pub right: Option<Vec<f32>>,
    pub rate: f32,
}

fn has_extension(path: &Path, list: &[&str]) -> bool {
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    extension.is_some_and(|e| list.contains(&e.as_str()))
}

pub fn is_sample(path: &Path) -> bool {
    has_extension(path, EXTENSIONS)
}

pub fn is_font(path: &Path) -> bool {
    has_extension(path, FONTS)
}

pub fn is_sfz(path: &Path) -> bool {
    has_extension(path, &["sfz"])
}

pub fn loop_points(data: &[u8]) -> Option<(u32, u32)> {
    let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    if data.get(..4)? != b"RIFF" || data.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut at = 12;
    loop {
        let long = word(at + 4)? as usize;
        if &data[at..at + 4] == b"smpl" {
            let body = at + 8;
            return (word(body + 28)? > 0).then_some((word(body + 44)?, word(body + 48)?));
        }
        at += 8 + long + long % 2;
    }
}

pub fn decode(data: Vec<u8>, name: &Path) -> Result<Decoded, String> {
    let mut hint = Hint::new();
    if let Some(extension) = name.extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }
    let stream = MediaSourceStream::new(Box::new(Cursor::new(data)), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(&hint, stream, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| e.to_string())?;
    let track = format.default_track(TrackType::Audio).ok_or("the file has no sound in it")?;
    let id = track.id;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or("the sound format is not known")?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| e.to_string())?;
    let mut sides: [Vec<f32>; 2] = Default::default();
    let mut planes: Vec<Vec<f32>> = Vec::new();
    let (mut rate, mut channels) = (0, 0);
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.to_string()),
        };
        if packet.track_id != id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(audio) => {
                rate = audio.spec().rate();
                channels = audio.num_planes();
                audio.copy_to_vecs_planar(&mut planes);
                for (side, plane) in sides.iter_mut().zip(&planes) {
                    side.extend_from_slice(plane);
                }
            }
            Err(Error::DecodeError(e)) => log::warn!("{}: {e}", name.display()),
            Err(e) => return Err(e.to_string()),
        }
        if sides[0].len() > LONGEST {
            return Err("the file is longer than an hour".into());
        }
    }
    let [left, right] = sides;
    if left.is_empty() || rate == 0 {
        return Err("the file has no sound in it".into());
    }
    Ok(Decoded { left, right: (channels > 1).then_some(right), rate: rate as f32 })
}

pub fn load(path: &Path) -> Result<Decoded, String> {
    decode(std::fs::read(path).map_err(|e| e.to_string())?, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wav::{Depth, WavFile, write_all};

    #[test]
    fn a_written_file_reads_back_at_every_depth() {
        let dir = std::env::temp_dir().join(format!("zeststepper-audio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let left: Vec<f32> = (0..5000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let right: Vec<f32> = left.iter().map(|x| -x).collect();
        for (depth, error) in [(Depth::Sixteen, 1e-4), (Depth::TwentyFour, 1e-6), (Depth::Float, 0.0)] {
            let path = dir.join("test.wav");
            write_all(&path, &left, &right, 44_100, depth).unwrap();
            let back = load(&path).unwrap();
            assert_eq!((back.left.len(), back.rate), (5000, 44_100.0));
            let worst = back.right.unwrap().iter().zip(&right).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(worst <= error, "{depth:?} is off by {worst}");
        }
        assert!(WavFile::create(&dir.join("no/such/folder.wav"), 48_000, Depth::Float).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn something_else_is_an_error() {
        assert!(decode(b"not sound at all".to_vec(), Path::new("a.wav")).is_err());
        assert!(is_sample(Path::new("Kick.WAV")) && !is_sample(Path::new("notes.txt")));
    }
}
