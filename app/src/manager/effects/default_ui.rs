use eframe::egui::Ui;
use strum::IntoEnumIterator;

use crate::{
    enums::{Direction, Effects},
    gui::style::SpacingStyle,
    manager::profile::Profile,
};

pub fn show(ui: &mut Ui, profile: &mut Profile, update_lights: &mut bool, spacing: &SpacingStyle) {
    ui.scope(|ui| {
        ui.style_mut().spacing.item_spacing = spacing.default;

        show_direction(ui, profile, update_lights);
        show_base_color(ui, profile, update_lights);
    });
}

pub fn show_direction(ui: &mut Ui, profile: &mut Profile, update_lights: &mut bool) {
    if !profile.effect.takes_direction() {
        return;
    }

    ui.horizontal(|ui| {
        ui.label("Direction:");
        for val in Direction::iter() {
            let label = match val {
                Direction::Left => "◀ Left",
                Direction::Right => "Right ▶",
            };
            *update_lights |= ui.selectable_value(&mut profile.direction, val, label).changed();
        }
    });
}

pub fn show_base_color(ui: &mut Ui, profile: &mut Profile, update_lights: &mut bool) {
    if matches!(profile.effect, Effects::Ripple) {
        ui.horizontal(|ui| {
            *update_lights |= ui.color_edit_button_srgb(&mut profile.base_color).changed();
            ui.label("Idle Base Color");
        });
    }
}
