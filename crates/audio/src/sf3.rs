use std::borrow::Cow;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::sample_file::decode;

const HEADER: usize = 46;
const COMPRESSED: u16 = 0x10;
const PADDING: usize = 46;

struct Chunk<'a> {
    name: &'a [u8],
    data: &'a [u8],
}

fn number(data: &[u8], at: usize) -> usize {
    data.get(at..at + 4).and_then(|b| b.try_into().ok()).map_or(0, |b| u32::from_le_bytes(b) as usize)
}

fn chunks(mut data: &[u8]) -> Vec<Chunk<'_>> {
    let mut list = Vec::new();
    while data.len() >= 8 {
        let long = number(data, 4).min(data.len() - 8);
        list.push(Chunk { name: &data[..4], data: &data[8..8 + long] });
        data = &data[(8 + long + (long & 1)).min(data.len())..];
    }
    list
}

fn put(out: &mut Vec<u8>, name: &[u8], data: &[u8]) {
    out.extend_from_slice(name);
    out.extend((data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}

fn is_compressed(header: &[u8]) -> bool {
    u16::from_le_bytes([header[44], header[45]]) & COMPRESSED != 0
}

fn frames(header: &[u8], sound: &[u8]) -> Vec<i16> {
    let (start, end) = (number(header, 20), number(header, 24));
    if !is_compressed(header) {
        let raw = sound.get(start * 2..end * 2).unwrap_or_default();
        return raw.as_chunks().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
    }
    let Some(file) = sound.get(start..end) else { return Vec::new() };
    let decoded = decode(file.to_vec(), Path::new("sample.ogg"));
    let left = decoded.inspect_err(|e| log::warn!("A sample of the SoundFont: {e}")).map_or_else(|_| Vec::new(), |d| d.left);
    left.iter().map(|x| (x.clamp(-1.0, 1.0) * 32767.0).round() as i16).collect()
}

pub fn plain(data: &[u8]) -> Result<Cow<'_, [u8]>, String> {
    let body = data.get(12..).filter(|_| data.starts_with(b"RIFF") && &data[8..12] == b"sfbk").ok_or("this is not a SoundFont")?;
    let lists = chunks(body);
    let list = |name: &[u8]| lists.iter().find(|c| c.name == b"LIST" && c.data.starts_with(name)).map(|c| &c.data[4..]);
    let (Some(sounds), Some(tables)) = (list(b"sdta"), list(b"pdta")) else { return Ok(Cow::Borrowed(data)) };
    let (sounds, tables) = (chunks(sounds), chunks(tables));
    let sound = sounds.iter().find(|c| c.name == b"smpl").map_or(&[][..], |c| c.data);
    let headers = tables.iter().find(|c| c.name == b"shdr").map_or(&[][..], |c| c.data);
    let headers = headers.as_chunks::<HEADER>().0;
    if !headers.iter().any(|h| is_compressed(h)) {
        return Ok(Cow::Borrowed(data));
    }
    let ready: Vec<Mutex<Vec<i16>>> = headers.iter().map(|_| Mutex::default()).collect();
    let next = AtomicUsize::new(0);
    let work = || {
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(header) = headers.get(at) else { break };
            let made = frames(header, sound);
            if let Ok(mut place) = ready[at].lock() {
                *place = made;
            }
        }
    };
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
    std::thread::scope(|scope| (0..threads).for_each(|_| _ = scope.spawn(work)));
    let mut wave: Vec<u8> = Vec::new();
    let mut table: Vec<u8> = Vec::new();
    for (header, made) in headers.iter().zip(ready) {
        let made = made.into_inner().unwrap_or_default();
        let start = wave.len() / 2;
        let from = if is_compressed(header) { 0 } else { number(header, 20) };
        let moved = |at: usize| (start + number(header, at).saturating_sub(from).min(made.len())) as u32;
        let kind = u16::from_le_bytes([header[44], header[45]]) & !COMPRESSED;
        table.extend_from_slice(&header[..20]);
        [start as u32, (start + made.len()) as u32, moved(28), moved(32)].iter().for_each(|n| table.extend(n.to_le_bytes()));
        table.extend_from_slice(&header[36..44]);
        table.extend(kind.to_le_bytes());
        made.iter().for_each(|x| wave.extend(x.to_le_bytes()));
        wave.resize(wave.len() + PADDING * 2, 0);
    }
    if wave.len() > u32::MAX as usize - data.len() {
        return Err("the SoundFont is larger than 4 GB when unpacked".into());
    }
    let mut out = b"RIFF\0\0\0\0sfbk".to_vec();
    out.reserve(wave.len() + data.len() - sound.len());
    for chunk in &lists {
        let mut inner = chunk.data.get(..4).unwrap_or_default().to_vec();
        match &inner[..] {
            b"sdta" => put(&mut inner, b"smpl", &wave),
            b"pdta" => tables.iter().for_each(|t| put(&mut inner, t.name, if t.name == b"shdr" { &table } else { t.data })),
            _ => inner = chunk.data.to_vec(),
        }
        put(&mut out, chunk.name, &inner);
    }
    let long = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&long.to_le_bytes());
    Ok(Cow::Owned(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_soundfont_stays_as_it_is() {
        let file = include_bytes!("../../dsp/tests/tone.sf2");
        assert!(matches!(plain(file), Ok(Cow::Borrowed(_))));
        assert!(plain(b"RIFFxxxxWAVE").is_err() && plain(b"").is_err());
    }
}
