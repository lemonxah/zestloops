use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

const FOLDER_ENV: &str = "ZESTBAY_CONFIG_DIR";

#[derive(Debug, Clone, PartialEq)]
pub struct BayPreset {
    pub name: String,
    pub params: Vec<(usize, f32)>,
    pub state: Option<String>,
}

pub fn bay_folder() -> PathBuf {
    let named = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    named(FOLDER_ENV).unwrap_or_else(|| {
        let base = named("XDG_CONFIG_HOME").or_else(|| std::env::home_dir().map(|home| home.join(".config")));
        base.unwrap_or_default().join("zestbay")
    })
}

fn read(path: PathBuf) -> Value {
    std::fs::read(path).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
}

pub fn bay_presets(folder: &Path, uri: &str) -> Vec<BayPreset> {
    let store = read(folder.join("presets.json"));
    let Some(presets) = store["plugins"][uri]["presets"].as_object() else { return Vec::new() };
    let param = |p: &Value| Some((p["port_index"].as_u64()? as usize, p["value"].as_f64()? as f32));
    let state = |preset: &Value| {
        let entries = preset["lv2_state"].as_array().filter(|entries| !entries.is_empty())?;
        serde_json::to_vec(entries).ok().map(|data| STANDARD.encode(data))
    };
    let preset = |(name, preset): (&String, &Value)| BayPreset {
        name: name.clone(),
        params: preset["params"].as_array().into_iter().flatten().filter_map(param).collect(),
        state: state(preset),
    };
    presets.iter().map(preset).collect()
}

pub fn bay_plugin_folders(folder: &Path) -> BTreeMap<String, Vec<PathBuf>> {
    let settings = read(folder.join("preferences.json"));
    let Some(formats) = settings["plugin_paths"].as_object() else { return BTreeMap::new() };
    let folders = |paths: &Value| -> Vec<PathBuf> {
        paths["extra"].as_array().into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).collect()
    };
    formats.iter().map(|(format, paths)| (format.clone(), folders(paths))).filter(|(_, paths)| !paths.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_folders_of_zestbay_are_read() {
        let folder = std::env::temp_dir().join(format!("zeststepper-bay-files-{}", std::process::id()));
        assert_eq!(bay_presets(&folder, "urn:a"), []);
        std::fs::create_dir_all(&folder).unwrap();
        let entry = serde_json::json!({ "key_uri": "urn:k", "type_uri": "urn:t", "value": [1, 2], "flags": 1 });
        let presets = serde_json::json!({ "selected": {}, "plugins": { "urn:a": { "presets": {
            "Bright": { "params": [{ "symbol": "gain", "port_index": 4, "value": 0.5 }] },
            "Dark": { "params": [], "lv2_state": [entry] },
        } } } });
        let settings = serde_json::json!({ "plugin_paths": {
            "clap": { "extra": ["/one", "/two"], "standard": true }, "lv2": { "extra": [], "standard": true },
        } });
        std::fs::write(folder.join("presets.json"), presets.to_string()).unwrap();
        std::fs::write(folder.join("preferences.json"), settings.to_string()).unwrap();
        let found = bay_presets(&folder, "urn:a");
        assert_eq!(found[0], BayPreset { name: "Bright".into(), params: vec![(4, 0.5)], state: None });
        let state = STANDARD.decode(found[1].state.as_ref().unwrap()).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&state).unwrap(), serde_json::json!([entry]));
        assert_eq!(bay_presets(&folder, "urn:b"), []);
        let folders = bay_plugin_folders(&folder);
        assert_eq!(folders.into_iter().collect::<Vec<_>>(), [("clap".to_string(), vec!["/one".into(), "/two".into()])]);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
