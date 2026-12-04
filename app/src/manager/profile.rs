use std::{convert::TryInto, path::Path};

use crate::{
    enums::{Brightness, Direction, Effects},
    util::StorageTrait,
};

use error_stack::{Result, ResultExt};
use serde::{Deserialize, Deserializer, Serialize};
use thiserror::Error;

/// Fall back to `Effects::default()` when loading saved profiles that reference removed effects.
fn deserialize_effect_or_default<'de, D>(deserializer: D) -> std::result::Result<Effects, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    if value.as_object().is_some_and(|map| map.contains_key("AmbientLight")) {
        return Ok(Effects::AmbientLight);
    }
    Ok(serde_json::from_value(value).unwrap_or_default())
}

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct KeyboardZone {
    pub rgb: [u8; 3],
    pub enabled: bool,
}

impl Default for KeyboardZone {
    fn default() -> Self {
        Self {
            rgb: Default::default(),
            enabled: true,
        }
    }
}

type Zones = [KeyboardZone; 4];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: Option<String>,
    pub rgb_zones: Zones,
    #[serde(deserialize_with = "deserialize_effect_or_default")]
    pub effect: Effects,
    pub direction: Direction,
    pub speed: u8,
    pub brightness: Brightness,
    #[serde(default)]
    pub base_color: [u8; 3],
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: None,
            rgb_zones: Zones::default(),
            effect: Effects::default(),
            direction: Direction::default(),
            speed: 1,
            brightness: Brightness::default(),
            base_color: [0, 0, 0],
        }
    }
}

#[derive(Debug, Error)]
#[error("Could not load profile")]
pub struct LoadProfileError;

#[derive(Debug, Error)]
#[error("Could not save profile")]
pub struct SaveProfileError;

impl Profile {
    pub fn load_profile(path: &Path) -> Result<Self, LoadProfileError> {
        Self::load(path).change_context(LoadProfileError)
    }

    pub fn save_profile(&mut self, path: &Path) -> Result<(), SaveProfileError> {
        if self.name.is_none() {
            self.name = Some("Untitled".to_string());
        }
        self.save(path).change_context(SaveProfileError)
    }

    pub fn rgb_array(&self) -> [u8; 12] {
        self.rgb_zones.map(|zone| if zone.enabled { zone.rgb } else { [0; 3] }).concat().try_into().unwrap()
    }
}

pub fn arr_to_zones(arr: [u8; 12]) -> Zones {
    [
        KeyboardZone {
            rgb: arr[0..3].try_into().unwrap(),
            enabled: true,
        },
        KeyboardZone {
            rgb: arr[3..6].try_into().unwrap(),
            enabled: true,
        },
        KeyboardZone {
            rgb: arr[6..9].try_into().unwrap(),
            enabled: true,
        },
        KeyboardZone {
            rgb: arr[9..12].try_into().unwrap(),
            enabled: true,
        },
    ]
}

impl StorageTrait<'_> for Profile {}
