use std::sync::Arc;

use rustysynth::SoundFont;

use crate::sfz::Patch;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontSound {
    pub name: String,
    pub bank: i32,
    pub program: i32,
}

#[derive(Debug, Clone)]
pub struct Font {
    pub sounds: Vec<FontSound>,
    data: Data,
}

#[derive(Debug, Clone)]
enum Data {
    Font(Arc<SoundFont>),
    Patch(Arc<Patch>),
}

impl PartialEq for Font {
    fn eq(&self, other: &Self) -> bool {
        match (&self.data, &other.data) {
            (Data::Font(a), Data::Font(b)) => Arc::ptr_eq(a, b),
            (Data::Patch(a), Data::Patch(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Font {
    pub fn read(mut data: &[u8]) -> Result<Self, String> {
        let font = SoundFont::new(&mut data).map_err(|e| e.to_string())?;
        let sound = |preset: &rustysynth::Preset| FontSound {
            name: preset.get_name().trim().to_string(),
            bank: preset.get_bank_number(),
            program: preset.get_patch_number(),
        };
        let mut sounds: Vec<FontSound> = font.get_presets().iter().map(sound).collect();
        sounds.sort_by_key(|s| (s.bank, s.program));
        if sounds.is_empty() {
            return Err("the SoundFont has no sounds in it".into());
        }
        Ok(Self { sounds, data: Data::Font(Arc::new(font)) })
    }

    pub fn of_patch(name: String, patch: Patch) -> Self {
        Self { sounds: vec![FontSound { name, bank: 0, program: 0 }], data: Data::Patch(Arc::new(patch)) }
    }

    pub fn soundfont(&self) -> Option<&Arc<SoundFont>> {
        match &self.data {
            Data::Font(font) => Some(font),
            Data::Patch(_) => None,
        }
    }

    pub fn patch(&self) -> Option<&Arc<Patch>> {
        match &self.data {
            Data::Font(_) => None,
            Data::Patch(patch) => Some(patch),
        }
    }

    pub fn player(&self) -> &'static str {
        if self.patch().is_some() { "sfz" } else { "soundfont" }
    }
}
