use midly::num::{u4, u7, u15, u24, u28};
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, Track, TrackEvent, TrackEventKind};

use crate::project::Note;
use crate::time::{TICKS_PER_QUARTER, Tick};

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub name: String,
    pub channel: u8,
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MidiSong {
    pub bpm: Option<f64>,
    pub parts: Vec<Part>,
}

pub fn read(data: &[u8]) -> Result<MidiSong, String> {
    let smf = Smf::parse(data).map_err(|e| e.to_string())?;
    let Timing::Metrical(resolution) = smf.header.timing else {
        return Err("Files timed in seconds are not supported".into());
    };
    let scale = |tick: u64| (tick * TICKS_PER_QUARTER as u64 / resolution.as_int().max(1) as u64) as Tick;
    let mut song = MidiSong::default();
    for (index, track) in smf.tracks.iter().enumerate() {
        let mut tick = 0u64;
        let mut name = format!("Track {}", index + 1);
        let mut open: Vec<(u8, u8, u64, u8)> = Vec::new();
        let mut parts: Vec<Part> = Vec::new();
        for event in track {
            tick += event.delta.as_int() as u64;
            match event.kind {
                TrackEventKind::Meta(MetaMessage::Tempo(us)) if song.bpm.is_none() => {
                    song.bpm = Some(60_000_000.0 / us.as_int().max(1) as f64);
                }
                TrackEventKind::Meta(MetaMessage::TrackName(text)) => {
                    name = String::from_utf8_lossy(text).trim().to_string();
                }
                TrackEventKind::Midi { channel, message } => {
                    let channel = channel.as_int();
                    let (key, on) = match message {
                        MidiMessage::NoteOn { key, vel } => (key.as_int(), Some(vel.as_int()).filter(|v| *v > 0)),
                        MidiMessage::NoteOff { key, .. } => (key.as_int(), None),
                        _ => continue,
                    };
                    if let Some(at) = open.iter().position(|o| (o.0, o.1) == (channel, key)) {
                        let (_, _, start, velocity) = open.remove(at);
                        let from = scale(start);
                        let mut note = Note::new(from, scale(tick).saturating_sub(from).max(1), key);
                        note.velocity = velocity as f32 / 127.0;
                        match parts.iter_mut().find(|p| p.channel == channel) {
                            Some(part) => part.notes.push(note),
                            None => parts.push(Part { name: String::new(), channel, notes: vec![note] }),
                        }
                    }
                    if let Some(velocity) = on {
                        open.push((channel, key, tick, velocity));
                    }
                }
                _ => {}
            }
        }
        for mut part in parts {
            part.name = name.clone();
            part.notes.sort_by_key(|n| (n.start, n.key));
            song.parts.push(part);
        }
    }
    Ok(song)
}

pub fn write(song: &MidiSong) -> Vec<u8> {
    let mut tracks: Vec<Track> = Vec::new();
    let tempo = (60_000_000.0 / song.bpm.unwrap_or(120.0)).round() as u32;
    tracks.push(vec![
        TrackEvent { delta: u28::new(0), kind: TrackEventKind::Meta(MetaMessage::Tempo(u24::new(tempo))) },
        TrackEvent { delta: u28::new(0), kind: TrackEventKind::Meta(MetaMessage::EndOfTrack) },
    ]);
    for part in &song.parts {
        let mut events: Vec<(Tick, bool, Note)> =
            part.notes.iter().flat_map(|n| [(n.start, true, *n), (n.end(), false, *n)]).collect();
        events.sort_by_key(|(tick, on, _)| (*tick, *on));
        let mut track: Track =
            vec![TrackEvent { delta: u28::new(0), kind: TrackEventKind::Meta(MetaMessage::TrackName(part.name.as_bytes())) }];
        let mut last = 0;
        for (tick, on, note) in events {
            let key = u7::new(note.key.min(127));
            let message = if on {
                MidiMessage::NoteOn { key, vel: u7::new((note.velocity * 127.0).round().clamp(1.0, 127.0) as u8) }
            } else {
                MidiMessage::NoteOff { key, vel: u7::new(0) }
            };
            track.push(TrackEvent {
                delta: u28::new(tick - last),
                kind: TrackEventKind::Midi { channel: u4::new(part.channel.min(15)), message },
            });
            last = tick;
        }
        track.push(TrackEvent { delta: u28::new(0), kind: TrackEventKind::Meta(MetaMessage::EndOfTrack) });
        tracks.push(track);
    }
    let header = Header::new(Format::Parallel, Timing::Metrical(u15::new(TICKS_PER_QUARTER as u16)));
    let mut out = Vec::new();
    let _ = Smf { header, tracks }.write_std(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_and_tempo_survive_a_round_trip() {
        let mut soft = Note::new(960, 480, 72);
        soft.velocity = 64.0 / 127.0;
        let mut loud = Note::new(0, 960, 60);
        loud.velocity = 1.0;
        let again = Note { start: 960, ..loud };
        let song = MidiSong {
            bpm: Some(150.0),
            parts: vec![Part { name: "Lead".into(), channel: 2, notes: vec![loud, again, soft] }],
        };
        assert_eq!(read(&write(&song)).unwrap(), song);
    }

    #[test]
    fn anything_else_is_an_error() {
        assert!(read(b"RIFF").is_err());
    }
}
