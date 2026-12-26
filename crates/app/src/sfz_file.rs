use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use zeststepper_audio::sample_file;
use zeststepper_dsp::sfz::{self, Looping};
use zeststepper_dsp::{Font, Sample};

const MARK: &[u8; 8] = b"ZSTSFZ01";
const LARGEST: u64 = 3 << 30;

fn find(folder: &Path, name: &str) -> Option<PathBuf> {
    let plain = folder.join(name);
    if plain.is_file() {
        return Some(plain);
    }
    let mut at = folder.to_path_buf();
    for part in name.split('/').filter(|p| !p.is_empty() && *p != ".") {
        if part == ".." || at.join(part).exists() {
            at.push(part);
            continue;
        }
        let entries = std::fs::read_dir(&at).ok()?.flatten();
        let wanted = part.to_lowercase();
        at = entries.map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == wanted))?;
    }
    at.is_file().then_some(at)
}

fn put(out: &mut Vec<u8>, part: &[u8]) {
    out.extend((part.len() as u64).to_le_bytes());
    out.extend_from_slice(part);
}

pub fn pack(path: &Path, data: &[u8]) -> Result<Vec<u8>, String> {
    let folder = path.parent().unwrap_or(Path::new("."));
    let text = String::from_utf8_lossy(data);
    let mut read = |name: &str| {
        let file = find(folder, &name.replace('\\', "/"))?;
        std::fs::read(file).ok().map(|d| String::from_utf8_lossy(&d).into_owned())
    };
    let text = sfz::joined(&text, &mut read);
    let layout = sfz::read(&text)?;
    let mut out = MARK.to_vec();
    put(&mut out, text.as_bytes());
    let mut total = 0;
    let mut missing = Vec::new();
    for name in &layout.names {
        let Some(file) = find(folder, name).filter(|_| !sfz::is_made(name)) else {
            missing.extend((!sfz::is_made(name)).then(|| name.clone()));
            put(&mut out, &[]);
            continue;
        };
        total += std::fs::metadata(&file).map_or(0, |m| m.len());
        if total > LARGEST {
            return Err("the sounds of this file are larger than 3 GB".into());
        }
        put(&mut out, &std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?);
    }
    match missing.first() {
        Some(first) if missing.len() == layout.names.len() => Err(format!("the file {first} was not found")),
        Some(first) => {
            log::warn!("{}: {} sounds were not found, the first is {first}", path.display(), missing.len());
            Ok(out)
        }
        None => Ok(out),
    }
}

pub fn unpack(path: &Path, data: &[u8]) -> Result<Sample, String> {
    let mut rest = data.strip_prefix(MARK).ok_or("this is not a packed SFZ file")?;
    let mut parts = Vec::new();
    while let Some((long, after)) = rest.split_first_chunk::<8>() {
        let long = usize::try_from(u64::from_le_bytes(*long)).map_err(|e| e.to_string())?;
        let part = after.get(..long).ok_or("the packed SFZ file is cut off")?;
        parts.push(part);
        rest = &after[long..];
    }
    let (text, files) = parts.split_first().ok_or("the packed SFZ file is empty")?;
    let layout = sfz::read(&String::from_utf8_lossy(text))?;
    if files.len() != layout.names.len() {
        return Err("the packed SFZ file does not hold all its sounds".into());
    }
    let sounds: Vec<Mutex<Sample>> = files.iter().map(|_| Mutex::default()).collect();
    let next = AtomicUsize::new(0);
    let work = || {
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(file) = files.get(at) else { break };
            if let Some(made) = sfz::made(&layout.names[at]) {
                if let Ok(mut place) = sounds[at].lock() {
                    *place = made;
                }
                continue;
            }
            if file.is_empty() {
                continue;
            }
            match sample_file::decode(file.to_vec(), Path::new(&layout.names[at])) {
                Ok(d) => {
                    if let Ok(mut place) = sounds[at].lock() {
                        *place = Sample { left: d.left, right: d.right, rate: d.rate, font: None };
                    }
                }
                Err(e) => log::warn!("{}: {e}", layout.names[at]),
            }
        }
    };
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(files.len().max(1));
    std::thread::scope(|scope| (0..threads).for_each(|_| _ = scope.spawn(work)));
    let mut patch = layout.patch;
    patch.sounds = sounds.into_iter().map(|s| s.into_inner().unwrap_or_default()).collect();
    for zone in &mut patch.zones {
        let own = files.get(zone.sound).and_then(|f| sample_file::loop_points(f)).map(|(a, b)| (a as f64, b as f64 + 1.0));
        if zone.looping == Looping::Unset {
            zone.looping = if own.is_some() { Looping::Always } else { Looping::Never };
        }
        if zone.loops.is_none() {
            let length = patch.sounds[zone.sound].len() as f64;
            zone.loops = own.or(Some((0.0, length)));
        }
    }
    if patch.sounds.iter().all(Sample::is_empty) {
        return Err("none of its sounds could be read".into());
    }
    let name = path.file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    Ok(Sample::font(Font::of_patch(name, patch)))
}

pub fn is_packed(data: &[u8]) -> bool {
    data.starts_with(MARK)
}
