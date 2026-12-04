//! Shortcut Slot Manager: choose what each of the four cycle slots plays.

use eframe::egui::{self, Color32, ComboBox, Grid, RichText, Ui};

use crate::{
    hotkey_slots::{SlotTarget, SLOT_COUNT},
    manager::{profile::Profile, zone_animation::ZoneAnimation},
};

use super::keyboard_preview;

pub enum SlotAction {
    Save([SlotTarget; SLOT_COUNT]),
    Apply(usize, SlotTarget),
    EditProfile(String),
    EditAnimation(String),
}

#[derive(Default)]
pub struct SlotManager {
    /// Unsaved edits; `None` means "show the saved slots".
    draft: Option<[SlotTarget; SLOT_COUNT]>,
}

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Profile,
    Animation,
    Empty,
}

fn kind_of(t: &SlotTarget) -> Kind {
    match t {
        SlotTarget::Profile(_) => Kind::Profile,
        SlotTarget::Animation(_) => Kind::Animation,
        SlotTarget::Empty => Kind::Empty,
    }
}

pub fn preview_colors(target: &SlotTarget, profiles: &[Profile], animations: &[ZoneAnimation]) -> Option<[u8; 12]> {
    match target {
        SlotTarget::Profile(n) => profiles.iter().find(|p| p.name.as_deref() == Some(n)).map(Profile::rgb_array),
        SlotTarget::Animation(n) => animations.iter().find(|a| &a.name == n).map(|a| a.frames.first().map(|f| f.rgb_array()).unwrap_or([0; 12])),
        SlotTarget::Empty => None,
    }
}

impl SlotManager {
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self, ui: &mut Ui, saved: &[SlotTarget; SLOT_COUNT], profiles: &[Profile], animations: &[ZoneAnimation], cycle_index: Option<usize>, lighting_off: bool, shortcut_label: &str,
    ) -> Option<SlotAction> {
        let mut action = None;
        let draft = self.draft.get_or_insert_with(|| saved.clone());

        ui.label(RichText::new(format!("{shortcut_label} cycles: slot 1, 2, 3, 4, then RGB Off, then back to slot 1")).strong());
        ui.small("Slots point to saved profiles or zone animations. Changing a slot never changes or deletes the item itself.");
        ui.add_space(4.0);

        Grid::new("slot-grid").num_columns(6).spacing([10.0, 8.0]).striped(true).show(ui, |ui| {
            ui.strong("Press");
            ui.strong("Type");
            ui.strong("Plays");
            ui.strong("Colours");
            ui.strong("");
            ui.strong("");
            ui.end_row();

            for i in 0..SLOT_COUNT {
                let active = cycle_index == Some(i) && !lighting_off;
                ui.label(RichText::new(format!("{}{}", if active { "▶ " } else { "" }, i + 1)).strong());

                let mut kind = kind_of(&draft[i]);
                let before = kind;
                ComboBox::from_id_salt(("slot-kind", i))
                    .width(110.0)
                    .selected_text(match kind {
                        Kind::Profile => "Saved profile",
                        Kind::Animation => "Zone animation",
                        Kind::Empty => "Empty (skip)",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut kind, Kind::Profile, "Saved profile");
                        ui.selectable_value(&mut kind, Kind::Animation, "Zone animation");
                        ui.selectable_value(&mut kind, Kind::Empty, "Empty (skip)");
                    });
                if kind != before {
                    draft[i] = match kind {
                        Kind::Profile => profiles.first().and_then(|p| p.name.clone()).map_or(SlotTarget::Empty, SlotTarget::Profile),
                        Kind::Animation => animations.first().map_or(SlotTarget::Empty, |a| SlotTarget::Animation(a.name.clone())),
                        Kind::Empty => SlotTarget::Empty,
                    };
                }

                let missing = !matches!(draft[i], SlotTarget::Empty) && preview_colors(&draft[i], profiles, animations).is_none();
                let label = if missing { format!("⚠ {} (missing)", draft[i].label()) } else { draft[i].label().to_string() };
                ui.add_enabled_ui(!matches!(draft[i], SlotTarget::Empty), |ui| {
                    ComboBox::from_id_salt(("slot-item", i)).width(160.0).selected_text(label).show_ui(ui, |ui| match &draft[i] {
                        SlotTarget::Profile(_) => {
                            for p in profiles {
                                if let Some(n) = &p.name {
                                    if ui.selectable_label(draft[i] == SlotTarget::Profile(n.clone()), n).clicked() {
                                        draft[i] = SlotTarget::Profile(n.clone());
                                    }
                                }
                            }
                        }
                        SlotTarget::Animation(_) => {
                            if animations.is_empty() {
                                ui.label("Create one in Zone Animation Studio");
                            }
                            for a in animations {
                                if ui.selectable_label(draft[i] == SlotTarget::Animation(a.name.clone()), &a.name).clicked() {
                                    draft[i] = SlotTarget::Animation(a.name.clone());
                                }
                            }
                        }
                        SlotTarget::Empty => {}
                    });
                });

                match preview_colors(&draft[i], profiles, animations) {
                    Some(c) => keyboard_preview::swatches(ui, &c, 14.0),
                    None => {
                        ui.label("—");
                    }
                }

                let usable = !missing && !matches!(draft[i], SlotTarget::Empty);
                if ui.add_enabled(usable, egui::Button::new("⌨ Apply")).on_hover_text("Play this slot on the keyboard now").clicked() {
                    action = Some(SlotAction::Apply(i, draft[i].clone()));
                }
                if ui.add_enabled(usable, egui::Button::new("✏ Edit")).clicked() {
                    action = Some(match &draft[i] {
                        SlotTarget::Profile(n) => SlotAction::EditProfile(n.clone()),
                        SlotTarget::Animation(n) => SlotAction::EditAnimation(n.clone()),
                        SlotTarget::Empty => unreachable!(),
                    });
                }
                ui.end_row();
            }

            ui.label(RichText::new(format!("{}5", if lighting_off { "▶ " } else { "" })).strong());
            ui.label("RGB Off");
            ui.label(RichText::new("fixed").weak());
            keyboard_preview::swatches(ui, &[0; 12], 14.0);
            ui.end_row();
        });

        ui.add_space(6.0);
        let dirty = draft != saved;
        ui.horizontal(|ui| {
            if ui.add_enabled(dirty, egui::Button::new("💾 Save slots")).clicked() {
                action = Some(SlotAction::Save(draft.clone()));
            }
            if ui.add_enabled(dirty, egui::Button::new("Revert")).clicked() {
                *draft = saved.clone();
            }
            if dirty {
                ui.label(RichText::new("● unsaved changes").color(Color32::from_rgb(255, 190, 80)));
            }
        });

        if matches!(action, Some(SlotAction::Save(_))) {
            self.draft = None;
        }
        action
    }

    /// Drop the draft so the view reloads from saved slots (after external changes).
    pub fn reset(&mut self) {
        self.draft = None;
    }
}
