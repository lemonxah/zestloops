pub mod common;
pub mod analysis;
pub mod attacks;
pub mod beat;
pub mod ease;
pub mod effects;
pub mod fft;
pub mod font;
pub mod instruments;
pub mod params;
pub mod presets;
pub mod reader;
pub mod sample;
pub mod stretch;
pub mod sfz;
pub mod split;
pub mod trim;
pub mod voice;
pub mod waves;

use std::sync::Arc;

pub use font::Font;
pub use params::{ParamSpec, Scale};
pub use presets::{Preset, presets};
pub use sample::Sample;
pub use stretch::stretch;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Context {
    pub bpm: f32,
    pub playing: bool,
    pub quarter: f64,
}

impl Default for Context {
    fn default() -> Self {
        Self { bpm: 120.0, playing: false, quarter: 0.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct NoteOn {
    pub id: u32,
    pub key: f32,
    pub velocity: f32,
    pub pan: f32,
    pub feel: Feel,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Feel {
    pub release: f32,
    pub cutoff: f32,
    pub resonance: f32,
    pub x: f32,
    pub y: f32,
}

impl Feel {
    pub fn cutoff(self) -> f32 {
        (self.cutoff * 4.0).exp2()
    }

    pub fn sharpness(self) -> f32 {
        (self.resonance * 3.0).exp2()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MidiEvent {
    pub offset: u32,
    pub data: [u8; 3],
}

pub trait Instrument: Send {
    fn set_param(&mut self, index: usize, value: f32);
    fn note_on(&mut self, note: NoteOn);
    fn note_off(&mut self, id: u32);
    fn slide(&mut self, _key: f32, _frames: f32) {}
    fn midi(&mut self, _data: [u8; 3]) {}
    fn take_midi(&mut self, _to: &mut dyn FnMut(MidiEvent)) {}
    fn reset(&mut self);
    fn render(&mut self, left: &mut [f32], right: &mut [f32], context: &Context);
}

pub trait Effect: Send {
    fn set_param(&mut self, index: usize, value: f32);
    fn reset(&mut self);
    fn process(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>, context: &Context);
    fn latency(&self) -> usize {
        0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceType {
    Instrument,
    Effect,
}

#[derive(Debug, Clone, Copy)]
pub struct DeviceKind {
    pub id: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    pub kind: DeviceType,
    pub params: &'static [ParamSpec],
    pub has_key_input: bool,
}

impl DeviceKind {
    pub fn param(&self, id: &str) -> Option<usize> {
        self.params.iter().position(|p| p.id == id)
    }
}

const fn instrument(id: &'static str, name: &'static str, params: &'static [ParamSpec]) -> DeviceKind {
    DeviceKind { id, name, group: "Instruments", kind: DeviceType::Instrument, params, has_key_input: false }
}

const fn effect(id: &'static str, name: &'static str, group: &'static str, params: &'static [ParamSpec]) -> DeviceKind {
    DeviceKind { id, name, group, kind: DeviceType::Effect, params, has_key_input: false }
}

const fn keyed(kind: DeviceKind) -> DeviceKind {
    DeviceKind { has_key_input: true, ..kind }
}

pub const DEVICES: &[DeviceKind] = &[
    instrument("sampler", "Sampler", instruments::sampler::PARAMS),
    instrument("slicer", "Slicer", instruments::slicer::PARAMS),
    instrument("drum", "Drum Synth", instruments::drum::PARAMS),
    instrument("synth", "Synth", instruments::synth::PARAMS),
    instrument("fm", "FM Synth", instruments::fm::PARAMS),
    instrument("wavetable", "Wavetable Synth", instruments::wavetable::PARAMS),
    instrument("additive", "Additive Synth", instruments::additive::PARAMS),
    instrument("pluck", "Plucked String", instruments::pluck::PARAMS),
    instrument("grain", "Granular Player", instruments::grain::PARAMS),
    instrument("soundfont", "SoundFont Player", instruments::soundfont::PARAMS),
    instrument("sfz", "SFZ Player", instruments::sfz::PARAMS),
    instrument("midi", "MIDI Out", instruments::midi::PARAMS),
    effect("eq", "Equaliser", "Tone", effects::eq::PARAMS),
    effect("filter", "Filter", "Tone", effects::filter::PARAMS),
    keyed(effect("compressor", "Compressor", "Dynamics", effects::compressor::PARAMS)),
    effect("limiter", "Limiter", "Dynamics", effects::limiter::PARAMS),
    keyed(effect("gate", "Gate", "Dynamics", effects::gate::PARAMS)),
    effect("multiband", "Multiband Compressor", "Dynamics", effects::multiband::PARAMS),
    effect("transient", "Transient Shaper", "Dynamics", effects::transient::PARAMS),
    effect("delay", "Delay", "Space", effects::delay::PARAMS),
    effect("reverb", "Reverb", "Space", effects::reverb::PARAMS),
    effect("convolver", "Convolution Reverb", "Space", effects::convolver::PARAMS),
    effect("taps", "Multi-tap Delay", "Space", effects::taps::PARAMS),
    effect("chorus", "Chorus", "Modulation", effects::chorus::PARAMS),
    effect("flanger", "Flanger", "Modulation", effects::flanger::PARAMS),
    effect("phaser", "Phaser", "Modulation", effects::phaser::PARAMS),
    effect("tremolo", "Tremolo", "Modulation", effects::tremolo::PARAMS),
    effect("steps", "Step Gate", "Modulation", effects::steps::PARAMS),
    effect("pitch", "Pitch Shifter", "Modulation", effects::pitch::PARAMS),
    effect("shifter", "Frequency Shifter", "Modulation", effects::shifter::PARAMS),
    effect("stutter", "Stutter", "Modulation", effects::stutter::PARAMS),
    effect("tuner", "Pitch Correction", "Voice", effects::tuner::PARAMS),
    keyed(effect("vocoder", "Vocoder", "Voice", effects::vocoder::PARAMS)),
    effect("amp", "Amplifier", "Colour", effects::amp::PARAMS),
    effect("distortion", "Distortion", "Colour", effects::distortion::PARAMS),
    effect("crusher", "Bit Crusher", "Colour", effects::crusher::PARAMS),
    effect("stereo", "Stereo", "Utility", effects::utility::STEREO_PARAMS),
    effect("gain", "Gain", "Utility", effects::utility::GAIN_PARAMS),
    effect("insert", "External Insert", "Utility", effects::insert::PARAMS),
];

pub fn device(id: &str) -> Option<&'static DeviceKind> {
    DEVICES.iter().find(|d| d.id == id)
}

pub fn create_instrument(id: &str, sample_rate: f32, sample: Option<Arc<Sample>>) -> Option<Box<dyn Instrument>> {
    reader::prepare();
    let device: Box<dyn Instrument> = match id {
        "sampler" => Box::new(instruments::sampler::Sampler::new(sample_rate, sample)),
        "slicer" => Box::new(instruments::slicer::Slicer::new(sample_rate, sample)),
        "drum" => Box::new(instruments::drum::Drum::new(sample_rate)),
        "synth" => Box::new(instruments::synth::Synth::new(sample_rate)),
        "fm" => Box::new(instruments::fm::Fm::new(sample_rate)),
        "wavetable" => Box::new(instruments::wavetable::Wavetable::new(sample_rate, sample)),
        "additive" => Box::new(instruments::additive::Additive::new(sample_rate)),
        "pluck" => Box::new(instruments::pluck::Pluck::new(sample_rate)),
        "grain" => Box::new(instruments::grain::Granular::new(sample_rate, sample)),
        "soundfont" => Box::new(instruments::soundfont::SoundFontPlayer::new(sample_rate, sample.as_deref())),
        "midi" => Box::new(instruments::midi::MidiOut::default()),
        "sfz" => Box::new(instruments::sfz::SfzPlayer::new(sample_rate, sample.as_deref())),
        _ => return None,
    };
    Some(Box::new(ease::EasedInstrument::new(device, crate::device(id)?.params, sample_rate)))
}

pub fn create_effect(id: &str, sample_rate: f32, sample: Option<Arc<Sample>>) -> Option<Box<dyn Effect>> {
    let device: Box<dyn Effect> = match id {
        "eq" => Box::new(effects::eq::Eq::new(sample_rate)),
        "filter" => Box::new(effects::filter::Filter::new(sample_rate)),
        "compressor" => Box::new(effects::compressor::Compressor::new(sample_rate)),
        "limiter" => Box::new(effects::limiter::Limiter::new(sample_rate)),
        "gate" => Box::new(effects::gate::Gate::new(sample_rate)),
        "multiband" => Box::new(effects::multiband::Multiband::new(sample_rate)),
        "transient" => Box::new(effects::transient::Transient::new(sample_rate)),
        "tremolo" => Box::new(effects::tremolo::Tremolo::new(sample_rate)),
        "steps" => Box::new(effects::steps::Steps::new(sample_rate)),
        "pitch" => Box::new(effects::pitch::Pitch::new(sample_rate)),
        "delay" => Box::new(effects::delay::Delay::new(sample_rate)),
        "reverb" => Box::new(effects::reverb::Reverb::new(sample_rate)),
        "chorus" => Box::new(effects::chorus::Chorus::new(sample_rate)),
        "flanger" => Box::new(effects::flanger::Flanger::new(sample_rate)),
        "phaser" => Box::new(effects::phaser::Phaser::new(sample_rate)),
        "distortion" => Box::new(effects::distortion::Distortion::new(sample_rate)),
        "crusher" => Box::new(effects::crusher::Crusher::new(sample_rate)),
        "stereo" => Box::new(effects::utility::Stereo::new(sample_rate)),
        "convolver" => Box::new(effects::convolver::Convolver::new(sample_rate, sample)),
        "taps" => Box::new(effects::taps::Taps::new(sample_rate)),
        "shifter" => Box::new(effects::shifter::Shifter::new(sample_rate)),
        "stutter" => Box::new(effects::stutter::Stutter::new(sample_rate)),
        "tuner" => Box::new(effects::tuner::Tuner::new(sample_rate)),
        "vocoder" => Box::new(effects::vocoder::Vocoder::new(sample_rate)),
        "amp" => Box::new(effects::amp::Amp::new(sample_rate)),
        "gain" => Box::new(effects::utility::Gain::new(sample_rate)),
        "insert" => Box::new(effects::insert::Through),
        _ => return None,
    };
    Some(Box::new(ease::EasedEffect::new(device, crate::device(id)?.params, sample_rate)))
}

pub fn latency(id: &str, sample_rate: f32) -> usize {
    match id {
        "limiter" => effects::limiter::latency(sample_rate),
        "convolver" => effects::convolver::BLOCK,
        "tuner" => effects::tuner::latency(sample_rate),
        _ => 0,
    }
}

pub fn takes_sample(id: &str) -> bool {
    matches!(id, "sampler" | "slicer" | "wavetable" | "grain" | "soundfont" | "sfz" | "convolver")
}

#[cfg(test)]
mod tests;
