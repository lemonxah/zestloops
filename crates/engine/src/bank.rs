use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::sync::Arc;

use zeststepper_dsp::{Sample, stretch};
use zeststepper_model::{ClipSource, Playback, Project, SampleId, Sound};

pub type StretchKey = (SampleId, u32);

#[derive(Debug, Clone, Default)]
pub struct SampleBank {
    samples: HashMap<SampleId, Arc<Sample>>,
    stretched: HashMap<StretchKey, Arc<Sample>>,
    version: u64,
}

impl Deref for SampleBank {
    type Target = HashMap<SampleId, Arc<Sample>>;

    fn deref(&self) -> &Self::Target {
        &self.samples
    }
}

impl SampleBank {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn insert(&mut self, id: SampleId, sample: Arc<Sample>) {
        self.samples.insert(id, sample);
        self.stretched.retain(|key, _| key.0 != id);
        self.version += 1;
    }

    pub fn insert_stretched(&mut self, key: StretchKey, sample: Arc<Sample>) {
        self.stretched.insert(key, sample);
        self.version += 1;
    }

    pub fn needed(&self, project: &Project) -> HashSet<StretchKey> {
        let need = |source: ClipSource| match source {
            ClipSource::Audio { sample, sound, .. } => {
                let seconds = self.samples.get(&sample)?.seconds();
                Some((sample, sound.playback(seconds, project.bpm).stretch()?))
            }
            _ => None,
        };
        project.clips.iter().filter_map(|c| need(c.source)).collect()
    }

    pub fn missing(&self, project: &Project) -> Vec<StretchKey> {
        self.needed(project).into_iter().filter(|key| !self.stretched.contains_key(key)).collect()
    }

    pub fn forget_unused(&mut self, project: &Project) {
        let needed = self.needed(project);
        self.stretched.retain(|key, _| needed.contains(key));
    }

    pub fn complete(&mut self, project: &Project) {
        for key in self.missing(project) {
            if let Some(sample) = self.samples.get(&key.0) {
                let new = stretch(sample, Playback::factor(key.1));
                self.insert_stretched(key, Arc::new(new));
            }
        }
    }

    pub fn for_clip(&self, id: SampleId, sound: &Sound, bpm: f64) -> Option<(Arc<Sample>, f64)> {
        let sample = self.samples.get(&id)?;
        let playback = sound.playback(sample.seconds(), bpm);
        let speed = playback.time * sample.rate as f64;
        let stretched = playback.stretch().and_then(|s| Some((self.stretched.get(&(id, s))?, Playback::factor(s))));
        Some(match stretched {
            Some((sample, factor)) => (sample.clone(), speed * factor),
            None => (sample.clone(), speed),
        })
    }
}
