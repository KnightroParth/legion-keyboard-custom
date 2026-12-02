//! The four configurable shortcut slots. Press order: slot 1..4, then Off, then slot 1.
//! Slots reference saved profiles / zone animations by name, so editing a slot
//! never modifies or deletes the referenced item.

use serde::{Deserialize, Serialize};

pub const SLOT_COUNT: usize = 4;

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq, Default)]
#[serde(tag = "kind", content = "name")]
pub enum SlotTarget {
    Profile(String),
    Animation(String),
    #[default]
    Empty,
}

impl SlotTarget {
    pub fn label(&self) -> &str {
        match self {
            Self::Profile(name) | Self::Animation(name) => name,
            Self::Empty => "(empty)",
        }
    }
}

/// Slots for a settings file that has none yet: empty until filled from the saved profiles.
pub fn default_slots() -> [SlotTarget; SLOT_COUNT] {
    Default::default()
}

/// First-run assignment: the first four saved profiles, in list order.
pub fn slots_from_profile_names<'a>(names: impl IntoIterator<Item = &'a str>) -> [SlotTarget; SLOT_COUNT] {
    let mut slots = default_slots();
    for (slot, name) in slots.iter_mut().zip(names) {
        *slot = SlotTarget::Profile(name.to_string());
    }
    slots
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CycleAction {
    Select(usize),
    TurnOff,
}

/// `usable[i]` is false for empty slots and slots whose target no longer exists;
/// those are skipped. After the last usable slot the lighting turns off.
pub fn next_action(current: Option<usize>, usable: [bool; SLOT_COUNT]) -> CycleAction {
    let start = current.map_or(0, |i| i + 1);
    (start..SLOT_COUNT).find(|&i| usable[i]).map_or(CycleAction::TurnOff, CycleAction::Select)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_four_slots_then_off_then_restarts() {
        let all = [true; 4];
        let mut current = None;
        for expected in 0..SLOT_COUNT {
            assert_eq!(next_action(current, all), CycleAction::Select(expected));
            current = Some(expected);
        }
        assert_eq!(next_action(current, all), CycleAction::TurnOff);
        // Off is represented as `None`, so the next press restarts at slot 1.
        assert_eq!(next_action(None, all), CycleAction::Select(0));
    }

    #[test]
    fn skips_unusable_slots() {
        let usable = [false, true, false, true];
        assert_eq!(next_action(None, usable), CycleAction::Select(1));
        assert_eq!(next_action(Some(1), usable), CycleAction::Select(3));
        assert_eq!(next_action(Some(3), usable), CycleAction::TurnOff);
    }

    #[test]
    fn no_usable_slots_means_off() {
        assert_eq!(next_action(None, [false; 4]), CycleAction::TurnOff);
    }

    #[test]
    fn first_run_slots_use_first_four_profiles() {
        let slots = slots_from_profile_names(["A", "B", "C", "D", "E"]);
        assert_eq!(slots, ["A", "B", "C", "D"].map(|n| SlotTarget::Profile(n.into())));
        let few = slots_from_profile_names(["A"]);
        assert_eq!(few[1], SlotTarget::Empty);
    }

    #[test]
    fn slot_json_format_is_stable() {
        let json = serde_json::to_string(&[SlotTarget::Profile("A".into()), SlotTarget::Animation("B".into()), SlotTarget::Empty]).unwrap();
        assert_eq!(json, r#"[{"kind":"Profile","name":"A"},{"kind":"Animation","name":"B"},{"kind":"Empty"}]"#);
    }
}
