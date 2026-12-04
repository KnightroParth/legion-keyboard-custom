use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    hotkey_service::KeyboardBrightness,
    hotkey_slots::{default_slots, slots_from_profile_names, SlotTarget, SLOT_COUNT},
    manager::{custom_effect::CustomEffect, profile::Profile, zone_animation::ZoneAnimation},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
pub struct Settings {
    pub profiles: Vec<Profile>,
    pub effects: Vec<CustomEffect>,
    // Up to 0.19.5
    #[serde(alias = "ui_state")]
    pub current_profile: Profile,
    #[serde(default)]
    pub hotkey_cycle_index: Option<usize>,
    #[serde(default)]
    pub lighting_off: bool,
    /// Added with the slot manager. Older files get the four original profiles.
    #[serde(default = "default_slots")]
    pub hotkey_slots: [SlotTarget; SLOT_COUNT],
    #[serde(default)]
    pub zone_animations: Vec<ZoneAnimation>,
    /// Name of the zone animation that was playing, so it resumes after restart.
    #[serde(default)]
    pub active_animation: Option<String>,
    /// Keyboard-wide brightness level (Super + Shift + Space).
    #[serde(default)]
    pub keyboard_brightness: KeyboardBrightness,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            profiles: Vec::new(),
            effects: Vec::new(),
            current_profile: Profile::default(),
            hotkey_cycle_index: None,
            lighting_off: false,
            hotkey_slots: default_slots(),
            zone_animations: Vec::new(),
            active_animation: None,
            keyboard_brightness: KeyboardBrightness::default(),
        }
    }
}

impl Settings {
    /// Load the settings from the configured path or generate default ones if an error occurs.
    /// An unreadable file is copied aside first so a later save cannot silently destroy it.
    pub fn load() -> Self {
        let path = Self::get_location();
        let Ok(string) = fs::read_to_string(&path) else {
            return Self::default();
        };
        match Self::parse(&string) {
            Ok(settings) => settings,
            Err(err) => {
                let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
                let backup = path.with_extension(format!("json.unreadable-{stamp}"));
                let copied = fs::copy(&path, &backup).is_ok();
                eprintln!(
                    "Legion RGB: could not parse {} ({err}); {}. Starting with defaults.",
                    path.display(),
                    if copied { format!("kept a copy at {}", backup.display()) } else { "failed to back it up".to_string() }
                );
                Self::default()
            }
        }
    }

    /// Parse settings JSON; files written before slots existed get the first four saved profiles.
    pub fn parse(text: &str) -> serde_json::Result<Self> {
        let value: serde_json::Value = serde_json::from_str(text)?;
        let has_slots = value.get("hotkey_slots").is_some();
        let mut settings: Self = serde_json::from_value(value)?;
        if !has_slots {
            settings.hotkey_slots = slots_from_profile_names(settings.profiles.iter().filter_map(|p| p.name.as_deref()));
        }
        Ok(settings)
    }

    /// Save the settings to the configured path (write to a temp file, then rename).
    pub fn save(&mut self) {
        let path = Self::get_location();
        if let Err(err) = Self::write_atomic(&path, &serde_json::to_string(&self).unwrap()) {
            eprintln!("Legion RGB: could not save settings to {}: {err}", path.display());
        }
    }

    fn write_atomic(path: &Path, contents: &str) -> std::io::Result<()> {
        let tmp = path.with_extension("json.tmp");
        let mut file = fs::File::create(&tmp)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        fs::rename(tmp, path)
    }

    fn get_location() -> PathBuf {
        let default = PathBuf::from("./settings.json");

        if let Ok(maybe_path) = env::var("LEGION_KEYBOARD_CONFIG") {
            let path = PathBuf::from(maybe_path);
            if path.exists() && path.is_file() {
                path
            } else {
                default
            }
        } else {
            default
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pre_slot_settings_migrate_to_default_slots() {
        let old = r#"{"profiles":[],"effects":[],"current_profile":{"name":null,"rgb_zones":[{"rgb":[0,0,0],"enabled":true},{"rgb":[0,0,0],"enabled":true},{"rgb":[0,0,0],"enabled":true},{"rgb":[0,0,0],"enabled":true}],"effect":"Static","direction":"Left","speed":1,"brightness":"Low"},"hotkey_cycle_index":3,"lighting_off":false}"#;
        let s = Settings::parse(old).unwrap();
        assert_eq!(s.hotkey_slots, default_slots()); // no saved profiles -> empty slots
        assert_eq!(s.hotkey_cycle_index, Some(3));
        assert!(s.zone_animations.is_empty());
        assert_eq!(s.active_animation, None);
    }

    #[test]
    fn pre_slot_settings_take_first_four_profiles() {
        let mut s = Settings::default();
        for n in ["A", "B", "C", "D", "E"] {
            s.profiles.push(Profile { name: Some(n.into()), ..Profile::default() });
        }
        let mut value = serde_json::to_value(&s).unwrap();
        value.as_object_mut().unwrap().remove("hotkey_slots");
        let parsed = Settings::parse(&value.to_string()).unwrap();
        assert_eq!(parsed.hotkey_slots, slots_from_profile_names(["A", "B", "C", "D"]));
    }
}
