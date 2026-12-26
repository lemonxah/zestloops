use std::path::Path;
use std::sync::Arc;

use zeststepper::stems;
use zeststepper_dsp::Sample;
use zeststepper_engine::render::{Settings, render};
use zeststepper_engine::{bank::SampleBank, score::PlayMode};
use zeststepper_model::{Note, Project, SampleId, TrackId};

const RATE: f32 = 44_100.0;

fn song() -> Project {
    let mut project = Project::starter();
    let ids: Vec<_> = project.channels.iter().map(|c| c.id).collect();
    let pattern = project.patterns[0].id;
    for (channel, steps) in ids.iter().zip([&[0usize, 8, 10][..], &[4, 12], &[], &[2, 6, 10, 14]]) {
        steps.iter().for_each(|s| project.toggle_step(pattern, *channel, *s, true));
    }
    let chord = [57u8, 60, 64, 69].map(|key| Note::new(0, 3800, key));
    project.set_notes(pattern, ids[4], chord.to_vec());
    let lane = project.lanes[0].id;
    for bar in 0..5 {
        project.add_clip(lane, bar * 3840, 3840, zeststepper_model::ClipSource::Pattern(pattern));
    }
    project
}

fn likeness(a: &[f32], b: &[f32]) -> f32 {
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x * y) as f64).sum::<f64>();
    (dot(a, b) / (dot(a, a) * dot(b, b)).sqrt().max(1e-12)) as f32
}

fn load(path: &Path) -> Vec<f32> {
    let Ok(loaded) = zeststepper::samples::load(SampleId(1), path.to_path_buf(), None) else { panic!("{path:?}") };
    loaded.sample.left.to_vec()
}

#[test]
#[ignore = "uses the program demucs, which reads its model from the network the first time"]
fn demucs_takes_the_drums_out_of_a_mix() {
    if !stems::is_possible() {
        return println!("demucs is not installed, nothing is tested");
    }
    let project = Arc::new(song());
    let tracks: Vec<TrackId> = project.tracks[1..].iter().map(|t| t.id).collect();
    let mut sounds = vec![Vec::new(); 3];
    let settings = Settings { rate: RATE, mode: PlayMode::Song, start: 0.0, longest_tail: 0.5, stems: tracks.clone() };
    render(&project, &SampleBank::new(), &settings, None, &mut |_| true, &mut |out| {
        let at = out.track.map(|t| 1 + (t == tracks[4]) as usize).unwrap_or(0);
        let place = &mut sounds[at];
        if out.track.is_none() || out.track == Some(tracks[0]) || at == 2 {
            place.extend_from_slice(out.left);
        } else {
            let from = place.len() - out.left.len();
            place[from..].iter_mut().zip(out.left).for_each(|(x, y)| *x += y);
        }
        Ok(())
    })
    .unwrap();
    let [mix, drums, chord] = [0, 1, 2].map(|i| sounds[i].clone());
    let folder = std::env::temp_dir().join(format!("zeststepper-demucs-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let parts = stems::separate(Path::new("demucs"), &Sample::mono(mix.clone(), RATE), &folder, "mix").unwrap();
    let part = |name: &str| load(&parts.iter().find(|p| p.0 == name).unwrap().1);
    let all = ["Drums", "Bass", "Vocals", "Rest"].map(part);
    std::fs::remove_dir_all(&folder).unwrap();
    let length = all.iter().map(Vec::len).min().unwrap().min(mix.len());
    let sum: Vec<f32> = (0..length).map(|i| all.iter().map(|p| p[i]).sum()).collect();
    let rest: Vec<f32> = (0..length).map(|i| all[1][i] + all[2][i] + all[3][i]).collect();
    let found = [likeness(&sum, &mix), likeness(&all[0], &drums), likeness(&rest, &chord), likeness(&all[0], &chord)];
    println!("the sum and the mix {:.3}, drums {:.3}, the others {:.3}, chord left in the drums {:.3}", found[0], found[1], found[2], found[3]);
    assert!(found[0] > 0.95 && found[1] > 0.8 && found[2] > 0.8 && found[3].abs() < 0.3, "{found:?}");
}
