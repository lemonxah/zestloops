use std::collections::BTreeMap;
use std::path::PathBuf;

use iced::Task;
use zeststepper_engine::PluginOwner;
use zeststepper_link::{bay_folder, bay_presets};
use zeststepper_model::{Device, MixerTrack, PluginRef, TrackId};

use crate::app::App;
use crate::message::{Message, PresetChoice};
use crate::patch_view::param_owner;
use crate::patches::{self, SavedPatch};
use crate::settings::presets_dir;

type Values = BTreeMap<String, f32>;

const PATCHES: [&str; 2] = ["effect patch", "instrument patch"];

const LONGEST: usize = 60;

pub const TRACKS: &str = "mixer track";

pub fn file_name(name: &str) -> String {
    let safe = |c: char| if c.is_alphanumeric() || " -_.()".contains(c) { c } else { '_' };
    name.trim().trim_start_matches('.').chars().map(safe).take(80).collect()
}

fn plugin_kind(plugin: &PluginRef) -> String {
    let uri: String = plugin.uri.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    let tail = uri.char_indices().rev().nth(LONGEST - 1).map_or(0, |c| c.0);
    format!("{} {}", plugin.format, &uri[tail..])
}

impl App {
    fn presets_folder(&self, kind: &str) -> PathBuf {
        self.own.as_ref().map_or_else(presets_dir, |own| own.join("presets")).join(kind)
    }

    fn preset_path(&self, kind: &str, name: &str) -> PathBuf {
        self.presets_folder(kind).join(format!("{}.json", file_name(name)))
    }

    pub fn preset_kind(&self, owner: PluginOwner) -> Option<String> {
        Some(match owner.device(self.project())? {
            Device::Patch(patch) => PATCHES[patch.plays as usize].into(),
            Device::BuiltIn { kind, .. } => kind.clone(),
            Device::Plugin(plugin) => plugin_kind(plugin),
        })
    }

    pub fn bay_files(&self) -> PathBuf {
        self.own.as_ref().map_or_else(bay_folder, |own| own.join("zestbay"))
    }

    pub fn bay_preset_names(&self, owner: PluginOwner) -> Vec<String> {
        let Some(Device::Plugin(plugin)) = owner.device(self.project()) else { return Vec::new() };
        bay_presets(&self.bay_files(), &plugin.uri).into_iter().map(|p| p.name).collect()
    }

    pub fn own_presets(&self, kind: &str) -> Vec<String> {
        let files = std::fs::read_dir(self.presets_folder(kind)).into_iter().flatten().flatten();
        let name = |file: std::fs::DirEntry| {
            let path = file.path();
            (path.extension()? == "json").then(|| path.file_stem().map(|n| n.to_string_lossy().into_owned()))?
        };
        let mut names: Vec<String> = files.filter_map(name).collect();
        names.sort_by_key(|n| n.to_lowercase());
        names
    }

    pub fn save_preset(&mut self, owner: PluginOwner, name: &str) {
        if file_name(name).is_empty() {
            return;
        }
        if matches!(owner.device(self.project()), Some(Device::Patch(_) | Device::Plugin(_))) {
            self.capture_plugin(owner);
        }
        let Some(kind) = self.preset_kind(owner) else { return };
        let text = match owner.device(self.project()) {
            Some(Device::BuiltIn { params, .. }) => serde_json::to_string_pretty(params),
            Some(Device::Plugin(plugin)) => serde_json::to_string(&PluginRef { info: Default::default(), ..plugin.clone() }),
            Some(device) => serde_json::to_string(&SavedPatch::new(self.project(), device)),
            None => return,
        };
        let text = text.unwrap_or_default();
        let path = self.preset_path(&kind, name);
        let result = std::fs::create_dir_all(self.presets_folder(&kind)).and_then(|()| std::fs::write(&path, text));
        match result {
            Ok(()) => self.toast(format!("Saved the preset {}", file_name(name))),
            Err(e) => self.error(format!("The preset could not be saved: {e}")),
        }
    }

    pub fn save_track_preset(&mut self, id: TrackId, name: &str) {
        let Some(mut track) = self.project().track(id).filter(|_| !file_name(name).is_empty()).cloned() else { return };
        track.slots.iter_mut().for_each(|s| s.only_in.clear());
        let text = serde_json::to_string_pretty(&track).unwrap_or_default();
        let path = self.preset_path(TRACKS, name);
        let result = std::fs::create_dir_all(self.presets_folder(TRACKS)).and_then(|()| std::fs::write(&path, text));
        match result {
            Ok(()) => self.toast(format!("Saved the mixer track preset {}", file_name(name))),
            Err(e) => self.error(format!("The preset could not be saved: {e}")),
        }
    }

    pub fn load_track_preset(&mut self, id: TrackId, name: &str) {
        let read = std::fs::read(self.preset_path(TRACKS, name)).map_err(|e| e.to_string());
        match read.and_then(|data| serde_json::from_slice::<MixerTrack>(&data).map_err(|e| e.to_string())) {
            Ok(track) => self.edit("Choose track preset", |p| p.apply_track(id, track)),
            Err(e) => self.error(format!("The preset could not be read: {e}")),
        }
    }

    pub fn remove_track_preset(&mut self, name: &str) {
        match std::fs::remove_file(self.preset_path(TRACKS, name)) {
            Ok(()) => self.toast(format!("Deleted the preset {name}")),
            Err(e) => self.error(format!("The preset could not be deleted: {e}")),
        }
    }

    pub fn remove_preset(&mut self, owner: PluginOwner, name: &str) {
        let Some(path) = self.preset_kind(owner).map(|kind| self.preset_path(&kind, name)) else { return };
        match std::fs::remove_file(path) {
            Ok(()) => self.toast(format!("Deleted the preset {name}")),
            Err(e) => self.error(format!("The preset could not be deleted: {e}")),
        }
    }

    fn load_patch(&mut self, owner: PluginOwner, plays: bool, choice: &PresetChoice) -> Task<Message> {
        let ready = match choice {
            PresetChoice::Factory(index) => patches::ready_made(plays, *index).map(Ok),
            PresetChoice::Own(name) => {
                let data = std::fs::read(self.preset_path(PATCHES[plays as usize], name)).ok();
                data.and_then(|data| serde_json::from_slice::<SavedPatch>(&data).ok()).filter(|s| s.patch.plays == plays).map(Err)
            }
            PresetChoice::Bay(_) => None,
        };
        let Some(ready) = ready else {
            self.error("The preset could not be read");
            return Task::none();
        };
        self.capture_plugin(owner);
        self.pick = Default::default();
        self.edit("Choose preset", |p| {
            let new = ready.map_or_else(|saved| saved.put_into(p), Device::Patch);
            let parts: Vec<u32> = match owner.device(p) {
                Some(Device::Patch(old)) => old.parts.iter().map(|part| part.id).collect(),
                _ => Vec::new(),
            };
            parts.into_iter().for_each(|part| p.remove_part(param_owner(owner), part));
            if let Some(device) = owner.device_mut(p) {
                *device = new;
            }
        });
        self.load_samples(Default::default())
    }

    pub fn load_preset(&mut self, owner: PluginOwner, choice: &PresetChoice) -> Task<Message> {
        if let Some(Device::Patch(patch)) = owner.device(self.project()) {
            let plays = patch.plays;
            return self.load_patch(owner, plays, choice);
        }
        if let Some(Device::Plugin(plugin)) = owner.device(self.project()) {
            let (kind, uri) = (plugin_kind(plugin), plugin.uri.clone());
            self.load_plugin(owner, &kind, &uri, choice);
        } else {
            self.load_values(owner, choice);
        }
        Task::none()
    }

    fn load_plugin(&mut self, owner: PluginOwner, kind: &str, uri: &str, choice: &PresetChoice) {
        let found = match choice {
            PresetChoice::Factory(_) => None,
            PresetChoice::Own(name) => {
                let saved = std::fs::read(self.preset_path(kind, name)).ok().and_then(|data| serde_json::from_slice::<PluginRef>(&data).ok());
                saved.filter(|p| p.uri == uri).map(|p| (p.state, p.params))
            }
            PresetChoice::Bay(name) => {
                let preset = bay_presets(&self.bay_files(), uri).into_iter().find(|p| p.name == *name);
                preset.map(|p| (p.state.map(Into::into), p.params))
            }
        };
        let Some((state, params)) = found else {
            return self.error("The preset could not be read");
        };
        self.capture_plugin(owner);
        self.edit("Choose preset", |p| {
            if let Some(Device::Plugin(plugin)) = owner.device_mut(p) {
                (plugin.state, plugin.params) = (state, params);
                plugin.turn += 1;
            }
        });
    }

    fn load_values(&mut self, owner: PluginOwner, choice: &PresetChoice) {
        let Some(kind) = self.preset_kind(owner).and_then(|kind| zeststepper_dsp::device(&kind)) else { return };
        let found: Option<Values> = match choice {
            PresetChoice::Factory(index) => zeststepper_dsp::presets(kind.id)
                .get(*index)
                .map(|p| p.values.iter().map(|(id, value)| (id.to_string(), *value)).collect()),
            PresetChoice::Own(name) => {
                std::fs::read(self.preset_path(kind.id, name)).ok().and_then(|data| serde_json::from_slice(&data).ok())
            }
            PresetChoice::Bay(_) => None,
        };
        let Some(found) = found else {
            return self.error("The preset could not be read");
        };
        let values: Values = kind.params.iter().map(|spec| {
            (spec.id.to_string(), spec.clamp(found.get(spec.id).copied().unwrap_or(spec.default)))
        }).collect();
        let name = match choice {
            PresetChoice::Factory(index) => zeststepper_dsp::presets(kind.id).get(*index).map_or("", |p| p.name),
            PresetChoice::Own(name) | PresetChoice::Bay(name) => name,
        };
        self.edit("Choose preset", |p| {
            if let Some(Device::BuiltIn { params, .. }) = owner.device_mut(p) {
                *params = values;
            }
            if let (Some(part), Some(Device::Patch(patch))) = (owner.part(), owner.host().device_mut(p))
                && let Some(part) = patch.part_mut(part).filter(|p| !p.name.is_empty() && p.device.samples().next().is_none())
            {
                part.name = name.into();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_plugin_has_its_own_folder() {
        let kind = |uri: &str| plugin_kind(&PluginRef { format: "LV2".into(), uri: uri.into(), ..PluginRef::default() });
        assert_eq!(kind("urn:a/b"), "LV2 urn_a_b");
        let long = "http://example.org/plugins/with/a/very/long/address/before/the/name";
        assert_ne!(kind(&format!("{long}/one")), kind(&format!("{long}/two")));
        assert_eq!(kind(&format!("{long}/one")).len(), 64);
    }

    #[test]
    fn names_stay_inside_the_folder() {
        assert_eq!(file_name(" ../Big: bass/2 "), "_Big_ bass_2");
        assert_eq!(file_name(".."), "");
        assert_eq!(file_name("a/b"), "a_b");
    }
}
