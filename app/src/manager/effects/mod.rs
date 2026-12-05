use default_ui::show_direction;
use eframe::egui::{self, RichText, Slider};
use strum::IntoEnumIterator;

use crate::{
    enums::{Effects, SwipeMode},
    gui::style::TEXT_MUTED,
    manager::profile::Profile,
};

pub mod ambient;
pub mod audio;
pub mod custom;
pub mod default_ui;
pub mod frequency_audio;
pub mod pomodoro;
pub mod ripple;
pub mod swipe;
pub mod wpm;
pub mod zones;

pub fn show_effect_ui(ui: &mut egui::Ui, profile: &mut Profile, update_lights: &mut bool, theme: &crate::gui::style::Theme) {
    let mut effect = profile.effect;

    match &mut effect {
        Effects::SmoothWave { mode, clean_with_black } | Effects::Swipe { mode, clean_with_black } => {
            ui.scope(|ui| {
                ui.style_mut().spacing.item_spacing = theme.spacing.default;

                show_direction(ui, profile, update_lights);
                ui.horizontal(|ui| {
                    ui.label("Swipe mode:");
                    for swipe_mode in SwipeMode::iter() {
                        *update_lights |= ui.selectable_value(mode, swipe_mode, format!("{swipe_mode:?}")).changed();
                    }
                    *update_lights |= ui.add_enabled(matches!(mode, SwipeMode::Fill), egui::Checkbox::new(clean_with_black, "Clean with black")).changed();
                });
            });
        }
        Effects::AudioVisualizer { sensitivity, random_colors } => {
            ui.scope(|ui| {
                ui.style_mut().spacing.item_spacing = theme.spacing.default;
                ui.horizontal(|ui| {
                    ui.label("Sensitivity:");
                    *update_lights |= ui.add(Slider::new(sensitivity, 0.0..=100.0).suffix("%")).changed();
                    *update_lights |= ui.checkbox(random_colors, "Randomize beat colors").changed();
                });
            });
        }
        Effects::Pomodoro { duration_mins } => {
            ui.scope(|ui| {
                ui.style_mut().spacing.item_spacing = theme.spacing.default;
                ui.horizontal(|ui| {
                    ui.label("Timer duration:");
                    *update_lights |= ui.add(Slider::new(duration_mins, 1..=60).suffix(" min")).changed();
                });
            });
        }
        Effects::FrequencyVisualizer { sensitivity } => {
            ui.scope(|ui| {
                ui.style_mut().spacing.item_spacing = theme.spacing.default;
                ui.horizontal(|ui| {
                    ui.label("FFT Sensitivity:");
                    *update_lights |= ui.add(Slider::new(sensitivity, 0.0..=100.0).suffix("%")).changed();
                });
            });
        }
        Effects::Static => {
            ui.label(RichText::new("Click any zone on the keyboard above or adjust zone colors directly.").small().color(TEXT_MUTED));
        }
        Effects::AmbientLight => {
            ui.label(RichText::new("Mirrors your primary screen colors across all 4 zones at 60 FPS.").small().color(TEXT_MUTED));
        }
        Effects::WpmHeatMap => {
            ui.label(RichText::new("Shifts from cool blue through purple and orange to red as your typing speed climbs.").small().color(TEXT_MUTED));
        }
        Effects::Breath | Effects::Smooth | Effects::OceanWave => {
            ui.label(RichText::new("Adjust brightness and animation speed from the bottom dock.").small().color(TEXT_MUTED));
        }
        Effects::Meteor => {
            ui.label(RichText::new("Bouncing light trail using Zone 1 color. Adjust speed from the bottom dock.").small().color(TEXT_MUTED));
        }
        _ => {
            default_ui::show(ui, profile, update_lights, &theme.spacing);
        }
    }

    profile.effect = effect;
}
