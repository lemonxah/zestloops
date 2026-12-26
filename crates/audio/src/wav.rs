use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use hound::{SampleFormat, WavReader, WavSpec, WavWriter};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    Sixteen,
    TwentyFour,
    Float,
}

impl Depth {
    pub const ALL: [Self; 3] = [Self::Sixteen, Self::TwentyFour, Self::Float];
}

impl std::fmt::Display for Depth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Sixteen => "16 bit",
            Self::TwentyFour => "24 bit",
            Self::Float => "32 bit float",
        })
    }
}

pub struct WavFile {
    writer: WavWriter<BufWriter<File>>,
    depth: Depth,
    noise: u32,
}

impl WavFile {
    pub fn create(path: &Path, rate: u32, depth: Depth) -> Result<Self, String> {
        let (bits_per_sample, sample_format) = match depth {
            Depth::Sixteen => (16, SampleFormat::Int),
            Depth::TwentyFour => (24, SampleFormat::Int),
            Depth::Float => (32, SampleFormat::Float),
        };
        let spec = WavSpec { channels: 2, sample_rate: rate, bits_per_sample, sample_format };
        let writer = WavWriter::create(path, spec).map_err(|e| e.to_string())?;
        Ok(Self { writer, depth, noise: 0x2545_f491 })
    }

    fn random(&mut self) -> f32 {
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        self.noise as f32 / u32::MAX as f32
    }

    pub fn write(&mut self, left: &[f32], right: &[f32]) -> Result<(), String> {
        for (l, r) in left.iter().zip(right) {
            for x in [*l, *r] {
                let written = match self.depth {
                    Depth::Float => self.writer.write_sample(x),
                    Depth::TwentyFour => {
                        self.writer.write_sample((x.clamp(-1.0, 1.0) as f64 * 8_388_607.0).round() as i32)
                    }
                    Depth::Sixteen => {
                        let dither = self.random() - self.random();
                        let value = (x.clamp(-1.0, 1.0) * 32_767.0 + dither).round().clamp(-32_768.0, 32_767.0);
                        self.writer.write_sample(value as i16)
                    }
                };
                written.map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub fn finish(self) -> Result<(), String> {
        self.writer.finalize().map_err(|e| e.to_string())
    }
}

pub type Take<'a> = dyn FnMut(u32, &[f32], &[f32]) -> Result<(), String> + 'a;

pub fn read_float(path: &Path, take: &mut Take<'_>) -> Result<(), String> {
    const FRAMES: usize = 4096;
    let mut reader = WavReader::open(path).map_err(|e| e.to_string())?;
    let rate = reader.spec().sample_rate;
    let (mut left, mut right) = (Vec::with_capacity(FRAMES), Vec::with_capacity(FRAMES));
    for sample in reader.samples::<f32>() {
        let sample = sample.map_err(|e| e.to_string())?;
        if left.len() == right.len() { &mut left } else { &mut right }.push(sample);
        if right.len() == FRAMES {
            take(rate, &left, &right)?;
            left.clear();
            right.clear();
        }
    }
    if right.is_empty() { Ok(()) } else { take(rate, &left, &right) }
}

pub fn write_all(path: &Path, left: &[f32], right: &[f32], rate: u32, depth: Depth) -> Result<(), String> {
    let mut file = WavFile::create(path, rate, depth)?;
    file.write(left, right)?;
    file.finish()
}
