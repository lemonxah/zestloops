use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use zeststepper_model::{Project, TrackId};

use crate::BLOCK;
use crate::bank::SampleBank;
use crate::controller::Controller;
use crate::crew::helper_count;
use crate::engine::{Message, Start};
use crate::score::PlayMode;

const LOAD_WAIT: Duration = Duration::from_secs(60);
const SWITCH_WAIT: Duration = Duration::from_secs(30);
const QUIET: f32 = 1e-4;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub rate: f32,
    pub mode: PlayMode,
    pub start: f64,
    pub longest_tail: f32,
    pub stems: Vec<TrackId>,
}

pub struct Output<'a> {
    pub track: Option<TrackId>,
    pub left: &'a [f32],
    pub right: &'a [f32],
}

pub fn render(
    project: &Arc<Project>,
    samples: &SampleBank,
    settings: &Settings,
    program: Option<PathBuf>,
    progress: &mut dyn FnMut(f32) -> bool,
    write: &mut dyn FnMut(Output<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let mut samples = samples.clone();
    samples.complete(project);
    let (mut controller, mut engine) = Controller::new(settings.rate, program, Arc::new(|| {}), true);
    let _threads = engine.crew().start(helper_count());
    controller.sync(project, settings.mode, &samples);
    let started = Instant::now();
    while controller.plugins.is_loading() {
        controller.poll();
        if started.elapsed() > LOAD_WAIT {
            return Err("A plugin took too long to load".into());
        }
        if !progress(0.0) {
            return Err("Cancelled".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let failures = controller.plugins.failures();
    if !failures.is_empty() {
        return Err(failures.join("\n"));
    }
    controller.plugins.set_offline(true);
    controller.plugins.save_states(None, SWITCH_WAIT);
    controller.sync(project, settings.mode, &samples);
    let length = match settings.mode {
        PlayMode::Pattern(id) => project.pattern(id).map_or(0, |p| p.length()),
        PlayMode::Song => project.song_length(),
    } as f64;
    if length == 0.0 {
        return Err("There is nothing to export: the song has no clips".into());
    }
    let stems: Vec<(TrackId, usize)> =
        settings.stems.iter().filter_map(|id| Some((*id, controller.track_index(*id)?))).collect();
    let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
    for _ in 0..4 {
        engine.process(&mut left, &mut right, &[]);
    }
    controller.send(Message::Seek(settings.start));
    controller.send(Message::Play(Start::Now));
    let mut skip = engine.latency();
    let mut waits: Vec<usize> = stems.iter().map(|(_, index)| engine.track_latency(*index)).collect();
    let mut tail = 0usize;
    let mut quiet = 0usize;
    let longest = (settings.longest_tail * settings.rate) as usize;
    let mut silent_blocks = settings.rate as usize / 4;
    silent_blocks = silent_blocks.max(engine.latency() + BLOCK);
    loop {
        engine.process(&mut left, &mut right, &[]);
        controller.poll();
        let from = skip.min(BLOCK);
        skip -= from;
        if from < BLOCK {
            write(Output { track: None, left: &left[from..], right: &right[from..] })?;
        }
        for ((track, index), wait) in stems.iter().zip(&mut waits) {
            let from = (*wait).min(BLOCK);
            *wait -= from;
            if from < BLOCK
                && let Some([l, r]) = engine.track_output(*index)
            {
                write(Output { track: Some(*track), left: &l[from..], right: &r[from..] })?;
            }
        }
        if engine.is_playing() {
            if !progress((controller.shared.tick.load() / length) as f32) {
                return Err("Cancelled".into());
            }
            continue;
        }
        let loud = left.iter().chain(&right).any(|x| x.abs() > QUIET);
        quiet = if loud { 0 } else { quiet + BLOCK };
        tail += BLOCK;
        if quiet >= silent_blocks || tail >= longest {
            break;
        }
    }
    let failures = controller.plugins.failures();
    if failures.is_empty() { Ok(()) } else { Err(failures.join("\n")) }
}
