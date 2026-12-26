mod read;
mod vst_preset;
mod write;
mod xml;

pub use read::{Imported, read};
pub use write::{SoundFile, write};

use crate::project::Device;

pub const EXTENSION: &str = "dawproject";
const PROJECT: &str = "project.xml";
const METADATA: &str = "metadata.xml";
const OWN: &str = "zeststepper:";

#[derive(serde::Serialize, serde::Deserialize)]
struct OwnState {
    device: Device,
    #[serde(default)]
    sounds: Vec<(crate::SampleId, String)>,
}

#[cfg(test)]
mod tests;
