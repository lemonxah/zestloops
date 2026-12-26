use std::path::{Path, PathBuf};
use std::sync::Arc;

use zeststepper_dsp::{Context, NoteOn, create_instrument};
use zeststepper_model::SampleId;

fn find(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let (path, kind) = (entry.path(), entry.file_type());
        if kind.is_ok_and(|k| k.is_dir()) && depth > 0 {
            find(&path, depth - 1, found);
        } else if path.extension().is_some_and(|e| e == "sf2" || e == "sf3" || e == "sfz") {
            found.push(path);
        }
    }
}

#[test]
#[ignore = "uses the SoundFont and SFZ files that are installed on this computer"]
fn installed_sound_libraries_can_be_played() {
    let mut found = Vec::new();
    find(Path::new("/usr/share"), 4, &mut found);
    find(Path::new("/usr/lib/lv2"), 4, &mut found);
    find(Path::new("/usr/lib/pd"), 4, &mut found);
    found.sort();
    let mut silent = Vec::new();
    for path in &found {
        let started = std::time::Instant::now();
        let loaded = match zeststepper::samples::load(SampleId(1), path.clone(), None) {
            Ok(loaded) => loaded,
            Err((_, message)) => {
                println!("{message}");
                silent.push(path);
                continue;
            }
        };
        let seconds = started.elapsed().as_secs_f32();
        let kind = if path.extension().is_some_and(|e| e == "sfz") { "sfz" } else { "soundfont" };
        let mut device = create_instrument(kind, 48_000.0, Some(Arc::clone(&loaded.sample))).unwrap();
        let context = Context { bpm: 120.0, playing: true, quarter: 0.0 };
        let mut peak = 0.0f32;
        for key in [36, 48, 60, 72] {
            device.note_on(NoteOn { id: key, key: key as f32, velocity: 0.9, pan: 0.0, ..Default::default() });
            for _ in 0..60 {
                let (mut left, mut right) = ([0.0; 256], [0.0; 256]);
                device.render(&mut left, &mut right, &context);
                peak = left.iter().chain(&right).fold(peak, |a, x| a.max(x.abs()));
            }
            device.note_off(key);
        }
        println!("{:60} loaded in {seconds:.2} s, peak {peak:.3}", path.display());
        if peak < 0.001 || !peak.is_finite() || peak > 8.0 {
            silent.push(path);
        }
    }
    assert!(silent.is_empty(), "{silent:?}");
}
