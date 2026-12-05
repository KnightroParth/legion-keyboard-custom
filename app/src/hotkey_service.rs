//! Slot cycling that runs outside the GUI loop.
//!
//! eframe barely runs `update()` while the window is hidden, so the shortcut must not depend on
//! it. The shared [`Settings`] value is the single source of truth for everything persisted;
//! the hotkey thread changes it under the lock, drives the effect manager directly, saves, and
//! then tells the GUI to refresh its copy.

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::{
    hotkey_slots::{next_action, CycleAction, SlotTarget},
    manager::ManagerHandle,
    persist::Settings,
};

pub type SharedSettings = Arc<Mutex<Settings>>;

/// Keyboard-wide brightness, stepped with Super + Shift + Space. `Full` leaves each profile's own
/// Low/High setting alone; `Medium` forces the hardware's Low level; `Dim` also scales the colours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyboardBrightness {
    Dim,
    Medium,
    #[default]
    Full,
}

impl KeyboardBrightness {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn next(self) -> Self {
        match self {
            Self::Full => Self::Medium,
            Self::Medium => Self::Dim,
            Self::Dim => Self::Full,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Dim => "Dim",
            Self::Medium => "Medium",
            Self::Full => "Bright",
        }
    }

    /// Make every following report to the keyboard use this level.
    pub fn apply(self) {
        legion_rgb_driver::set_output_level(match self {
            Self::Dim => 0,
            Self::Medium => 1,
            Self::Full => 2,
        });
    }
}

/// One Super + Shift + Space press: next brightness level, re-sent to the keyboard. Does not save.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn step_brightness(settings: &mut Settings, manager: Option<&ManagerHandle>) -> String {
    settings.keyboard_brightness = settings.keyboard_brightness.next();
    settings.keyboard_brightness.apply();
    if let Some(m) = manager {
        if !settings.lighting_off {
            restore(settings, m);
        }
    }
    format!("brightness {}", settings.keyboard_brightness.label())
}

pub fn target_exists(settings: &Settings, target: &SlotTarget) -> bool {
    match target {
        SlotTarget::Profile(n) => settings.profiles.iter().any(|p| p.name.as_deref() == Some(n.as_str())),
        SlotTarget::Animation(n) => settings.zone_animations.iter().any(|a| &a.name == n),
        SlotTarget::Empty => false,
    }
}

/// Play slot `index` and record it as the current cycle position. Does not save.
pub fn apply_slot(settings: &mut Settings, index: usize, manager: Option<&ManagerHandle>) -> Result<String, String> {
    let target = settings.hotkey_slots.get(index).cloned().ok_or("no such slot")?;
    match &target {
        SlotTarget::Profile(name) => {
            let profile = settings
                .profiles
                .iter()
                .find(|p| p.name.as_deref() == Some(name.as_str()))
                .cloned()
                .ok_or(format!("Profile '{name}' no longer exists"))?;
            if let Some(m) = manager {
                m.set_profile(profile.clone());
            }
            settings.current_profile = profile;
            settings.active_animation = None;
        }
        SlotTarget::Animation(name) => {
            let animation = settings
                .zone_animations
                .iter()
                .find(|a| &a.name == name)
                .cloned()
                .ok_or(format!("Animation '{name}' no longer exists"))?;
            if let Some(m) = manager {
                m.zone_animation(animation);
            }
            settings.active_animation = Some(name.clone());
        }
        SlotTarget::Empty => return Err("slot is empty".into()),
    }
    settings.hotkey_cycle_index = Some(index);
    settings.lighting_off = false;
    Ok(format!("slot {} -> {}", index + 1, target.label()))
}

/// One shortcut press: next usable slot, or Off after the last one. Does not save.
pub fn cycle(settings: &mut Settings, manager: Option<&ManagerHandle>) -> String {
    let usable = std::array::from_fn(|i| target_exists(settings, &settings.hotkey_slots[i]));
    let current = if settings.lighting_off { None } else { settings.hotkey_cycle_index };
    match next_action(current, usable) {
        CycleAction::TurnOff => {
            if let Some(m) = manager {
                m.turn_off();
            }
            settings.hotkey_cycle_index = None;
            settings.lighting_off = true;
            settings.active_animation = None;
            "lighting Off".into()
        }
        CycleAction::Select(i) => apply_slot(settings, i, manager).unwrap_or_else(|e| e),
    }
}

/// Put the keyboard back into the saved state (Off, a zone animation, or the current profile).
pub fn restore(settings: &Settings, manager: &ManagerHandle) -> String {
    if settings.lighting_off {
        manager.turn_off();
        return "RGB Off".into();
    }
    if let Some(animation) = settings.active_animation.as_ref().and_then(|n| settings.zone_animations.iter().find(|a| &a.name == n)) {
        manager.zone_animation(animation.clone());
        return format!("zone animation '{}'", animation.name);
    }
    manager.set_profile(settings.current_profile.clone());
    format!("profile '{}'", settings.current_profile.name.as_deref().unwrap_or("unnamed"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manager::{profile::Profile, zone_animation::ZoneAnimation};

    fn settings() -> Settings {
        let mut s = Settings::default();
        for n in ["Cyberpunk Neon", "Aurora Breath", "Neon Meteor", "Ocean Flow", "Other"] {
            s.profiles.push(Profile {
                name: Some(n.into()),
                ..Profile::default()
            });
        }
        s.hotkey_slots = crate::hotkey_slots::slots_from_profile_names(["Cyberpunk Neon", "Aurora Breath", "Neon Meteor", "Ocean Flow"]);
        s
    }

    #[test]
    fn full_cycle_with_default_slots() {
        let mut s = settings();
        let mut seen = Vec::new();
        for _ in 0..7 {
            seen.push(cycle(&mut s, None));
        }
        assert_eq!(
            seen,
            [
                "slot 1 -> Cyberpunk Neon",
                "slot 2 -> Aurora Breath",
                "slot 3 -> Neon Meteor",
                "slot 4 -> Ocean Flow",
                "lighting Off",
                "slot 1 -> Cyberpunk Neon",
                "slot 2 -> Aurora Breath",
            ]
        );
        assert_eq!(s.current_profile.name.as_deref(), Some("Aurora Breath"));
        assert!(!s.lighting_off);
    }

    #[test]
    fn off_state_survives_reload_and_next_press_restores_slot_1() {
        let mut s = settings();
        s.hotkey_cycle_index = Some(3);
        assert_eq!(cycle(&mut s, None), "lighting Off");
        let reloaded: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(reloaded.lighting_off);
        let mut reloaded = reloaded;
        assert_eq!(cycle(&mut reloaded, None), "slot 1 -> Cyberpunk Neon");
    }

    #[test]
    fn mixed_slots_with_animation_and_empty() {
        let mut s = settings();
        s.zone_animations.push(ZoneAnimation::new("Circuit".into()));
        s.hotkey_slots = [
            SlotTarget::Animation("Circuit".into()),
            SlotTarget::Empty,
            SlotTarget::Profile("Deleted".into()),
            SlotTarget::Profile("Ocean Flow".into()),
        ];
        assert_eq!(cycle(&mut s, None), "slot 1 -> Circuit");
        assert_eq!(s.active_animation.as_deref(), Some("Circuit"));
        assert_eq!(cycle(&mut s, None), "slot 4 -> Ocean Flow");
        assert_eq!(s.active_animation, None);
        assert_eq!(cycle(&mut s, None), "lighting Off");
        assert_eq!(cycle(&mut s, None), "slot 1 -> Circuit");
    }

    #[test]
    fn brightness_steps_down_then_wraps_and_persists() {
        let mut s = settings();
        let seen: Vec<String> = (0..4).map(|_| step_brightness(&mut s, None)).collect();
        assert_eq!(seen, ["brightness Medium", "brightness Dim", "brightness Bright", "brightness Medium"]);
        let reloaded: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(reloaded.keyboard_brightness, KeyboardBrightness::Medium);
        // Older settings files without the field keep full brightness.
        let mut v = serde_json::to_value(&s).unwrap();
        v.as_object_mut().unwrap().remove("keyboard_brightness");
        assert_eq!(serde_json::from_value::<Settings>(v).unwrap().keyboard_brightness, KeyboardBrightness::Full);
        KeyboardBrightness::Full.apply();
    }
}
