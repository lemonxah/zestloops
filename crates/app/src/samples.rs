use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use zeststepper_audio::{sample_file, sf3};
use zeststepper_dsp::{Font, Sample};
use zeststepper_dsp::instruments::slicer::Hits;
use zeststepper_engine::SampleBank;
use zeststepper_model::SampleId;

pub const PEAK_FRAMES: usize = 128;

#[derive(Debug, Clone, Default)]
pub struct Peaks(pub Vec<(f32, f32)>);

impl Peaks {
    pub fn of(sample: &Sample) -> Self {
        Self((0..sample.len()).step_by(PEAK_FRAMES).map(|at| sample.peaks(at, at + PEAK_FRAMES)).collect())
    }

    pub fn between(&self, from: f64, to: f64) -> (f32, f32) {
        let start = (from.max(0.0) as usize / PEAK_FRAMES).min(self.0.len());
        let end = ((to.max(0.0) as usize).div_ceil(PEAK_FRAMES)).clamp(start, self.0.len());
        self.0[start..end].iter().fold((0.0, 0.0), |(low, high), p| (p.0.min(low), p.1.max(high)))
    }
}

#[derive(Debug, Clone)]
pub struct Loaded {
    pub id: SampleId,
    pub data: Arc<Vec<u8>>,
    pub sample: Arc<Sample>,
    pub peaks: Arc<Peaks>,
    pub hits: Arc<Hits>,
}

#[derive(Default)]
pub struct Samples {
    pub bank: SampleBank,
    pub peaks: HashMap<SampleId, Arc<Peaks>>,
    pub hits: HashMap<SampleId, Arc<Hits>>,
    pub data: HashMap<SampleId, Arc<Vec<u8>>>,
    pub missing: HashMap<SampleId, String>,
}

pub fn decode(path: &Path, data: Vec<u8>) -> Result<Sample, String> {
    if crate::sfz_file::is_packed(&data) {
        return crate::sfz_file::unpack(path, &data);
    }
    if sample_file::is_font(path) {
        return Font::read(&sf3::plain(&data)?).map(Sample::font);
    }
    let decoded = sample_file::decode(data, path)?;
    Ok(Sample { left: decoded.left, right: decoded.right, rate: decoded.rate, font: None })
}

pub fn load(id: SampleId, path: PathBuf, data: Option<Vec<u8>>) -> Result<Loaded, (SampleId, String)> {
    let run = || {
        let data = match data {
            Some(data) => data,
            None => std::fs::read(&path).map_err(|e| e.to_string())?,
        };
        let data = if sample_file::is_sfz(&path) && !crate::sfz_file::is_packed(&data) { crate::sfz_file::pack(&path, &data)? } else { data };
        let sample = decode(&path, data.clone())?;
        let peaks = Arc::new(Peaks::of(&sample));
        let hits = Arc::new(Hits::of(&sample));
        Ok(Loaded { id, data: Arc::new(data), sample: Arc::new(sample), peaks, hits })
    };
    run().map_err(|e: String| (id, format!("{}: {e}", path.display())))
}

impl Samples {
    pub fn add(&mut self, loaded: Loaded) {
        self.missing.remove(&loaded.id);
        self.bank.insert(loaded.id, loaded.sample);
        self.peaks.insert(loaded.id, loaded.peaks);
        self.hits.insert(loaded.id, loaded.hits);
        self.data.insert(loaded.id, loaded.data);
    }

    pub fn knows(&self, id: SampleId) -> bool {
        self.bank.contains_key(&id) || self.missing.contains_key(&id)
    }
}
