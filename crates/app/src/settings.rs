use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zest_host_ipc::CatalogEntry;
use zeststepper_audio::Route;

use crate::record::{AtEnd, Begins};
use crate::windows::PageSize;

pub const SOUND: &str = "sound:";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub palette: String,
    pub sample_folders: Vec<PathBuf>,
    pub plugin_folders: Vec<PathBuf>,
    pub recent: Vec<PathBuf>,
    pub favourites: BTreeSet<String>,
    pub tags: BTreeMap<String, BTreeSet<String>>,
    pub output: Route,
    pub input: Route,
    pub hears_keyboards: bool,
    pub shares_transport: bool,
    pub leads_zestbay: bool,
    pub begins: Begins,
    pub at_end: AtEnd,
    pub lines_up: bool,
    pub replaces: bool,
    pub punches: bool,
    pub one_core: bool,
    pub previews_in_tempo: bool,
    pub metronome: bool,
    pub type_notes: bool,
    pub autosave_minutes: u32,
    pub scale: f32,
    pub keys: BTreeMap<String, String>,
    pub links: Vec<MidiLink>,
    pub controller_script: String,
    pub controller_port: Option<String>,
    pub pages: Vec<PageSize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MidiLink {
    pub channel: u8,
    pub controller: u8,
    pub to: String,
}

impl Default for Settings {
    fn default() -> Self {
        let music = home().join("Music");
        let folders = [music, home().join("Samples"), "/usr/share/sounds".into()];
        Self {
            palette: "Zest".into(),
            sample_folders: folders.into_iter().filter(|p| p.is_dir()).collect(),
            plugin_folders: Vec::new(),
            recent: Vec::new(),
            favourites: BTreeSet::new(),
            tags: BTreeMap::new(),
            output: Route::System,
            input: Route::System,
            hears_keyboards: true,
            shares_transport: true,
            leads_zestbay: true,
            begins: Begins::default(),
            at_end: AtEnd::default(),
            lines_up: true,
            replaces: false,
            punches: false,
            one_core: false,
            previews_in_tempo: false,
            metronome: false,
            type_notes: true,
            autosave_minutes: 2,
            scale: 1.0,
            keys: BTreeMap::new(),
            links: Vec::new(),
            controller_script: String::new(),
            controller_port: None,
            pages: Vec::new(),
        }
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into())
}

fn folder(variable: &str, fallback: &str) -> PathBuf {
    let base = std::env::var_os(variable).map(PathBuf::from).filter(|p| p.is_absolute());
    base.unwrap_or_else(|| home().join(fallback)).join("zeststepper")
}

pub fn config_dir() -> PathBuf {
    folder("XDG_CONFIG_HOME", ".config")
}

pub fn cache_dir() -> PathBuf {
    folder("XDG_CACHE_HOME", ".cache")
}

pub fn state_dir() -> PathBuf {
    folder("XDG_STATE_HOME", ".local/state")
}

pub fn presets_dir() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share").join("presets")
}

pub fn scripts_dir() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share").join("scripts")
}

pub fn controllers_dir() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share").join("controllers")
}

pub fn templates_dir() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share").join("templates")
}

pub fn recordings_dir() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share").join("recordings")
}

pub fn autosave_path() -> PathBuf {
    state_dir().join("autosave.zeststep")
}

fn write(path: PathBuf, value: &impl Serialize) {
    let result = serde_json::to_vec_pretty(value).map_err(std::io::Error::other).and_then(|data| {
        std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
        let part = path.with_extension("part");
        std::fs::write(&part, data)?;
        std::fs::rename(part, &path)
    });
    if let Err(e) = result {
        log::warn!("Could not write {}: {e}", path.display());
    }
}

fn read<T: serde::de::DeserializeOwned>(path: PathBuf) -> Option<T> {
    let data = std::fs::read(&path).ok()?;
    serde_json::from_slice(&data).map_err(|e| log::warn!("Could not read {}: {e}", path.display())).ok()
}

impl Settings {
    pub fn load() -> Self {
        read(config_dir().join("settings.json")).unwrap_or_default()
    }

    pub fn save(&self) {
        write(config_dir().join("settings.json"), self);
    }

    pub fn toggle_tag(&mut self, key: &str, tag: &str) {
        let tags = self.tags.entry(key.into()).or_default();
        if !tags.remove(tag) {
            tags.insert(tag.into());
        }
        self.tags.retain(|_, tags| !tags.is_empty());
    }

    pub fn is_tagged(&self, key: &str, tag: &str) -> bool {
        self.tags.get(key).is_some_and(|tags| tags.contains(tag))
    }

    pub fn known_tags(&self, about_sounds: bool) -> BTreeSet<&str> {
        let own = self.tags.iter().filter(|(key, _)| key.starts_with(SOUND) == about_sounds);
        own.flat_map(|(_, tags)| tags).map(String::as_str).collect()
    }

    pub fn add_recent(&mut self, path: &std::path::Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(8);
    }

    pub fn plugin_paths(&self, shared: &BTreeMap<String, Vec<PathBuf>>) -> serde_json::Value {
        let set = |format: &str| {
            let shared = shared.get(format).into_iter().flatten().filter(|f| !self.plugin_folders.contains(f));
            let folders: Vec<&PathBuf> = self.plugin_folders.iter().chain(shared).collect();
            (format.to_string(), serde_json::json!({ "standard": true, "extra": folders }))
        };
        ["clap", "vst3", "vst2", "lv2", "ladspa"].into_iter().map(set).collect::<serde_json::Map<_, _>>().into()
    }
}

pub fn load_catalog() -> Option<Vec<CatalogEntry>> {
    read(cache_dir().join("plugins.json"))
}

pub fn save_catalog(catalog: &[CatalogEntry]) {
    write(cache_dir().join("plugins.json"), &catalog);
}
