//! Visual preset browser for `custom-effects/` JSON effects.

use std::{
    fs,
    path::{Path, PathBuf},
};

use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Ui, Vec2};

use crate::manager::custom_effect::{CustomEffect, EffectType};

use super::{
    keyboard_preview,
    style::{ACCENT_LEGION, ACCENT_SOFT, BG_SURFACE_ALT, BORDER_SUBTLE, TEXT_MUTED, TEXT_PRIMARY},
};

const BUILTIN_PRESETS: [(&str, &str); 2] = [
    ("Fire", include_str!("../../../custom-effects/fire.json")),
    ("Lightning", include_str!("../../../custom-effects/lightning.json")),
];

pub struct PresetCatalog {
    pub presets: Vec<CustomEffect>,
}

impl Default for PresetCatalog {
    fn default() -> Self {
        Self::load()
    }
}

impl PresetCatalog {
    pub fn load() -> Self {
        let mut presets = Vec::new();

        for dir in candidate_dirs() {
            if let Ok(entries) = fs::read_dir(&dir) {
                let mut paths: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")))
                    .collect();
                paths.sort();

                for path in paths {
                    if let Ok(mut effect) = CustomEffect::from_file(&path) {
                        if effect.name.as_deref().map_or(true, str::is_empty) {
                            effect.name = path.file_stem().and_then(|s| s.to_str()).map(ToString::to_string);
                        }
                        if !presets.iter().any(|existing: &CustomEffect| existing.name == effect.name) {
                            presets.push(effect);
                        }
                    }
                }
            }
        }

        // Fall back to embedded presets when standalone binaries run without a `custom-effects/` folder.
        for (fallback_name, json) in BUILTIN_PRESETS {
            if let Ok(mut effect) = serde_json::from_str::<CustomEffect>(json) {
                if effect.name.as_deref().map_or(true, str::is_empty) {
                    effect.name = Some(fallback_name.to_string());
                }
                if !presets.iter().any(|existing| existing.name == effect.name) {
                    presets.push(effect);
                }
            }
        }

        Self { presets }
    }

    pub fn show_cards(&self, ui: &mut Ui, active_effect: Option<&CustomEffect>) -> Option<CustomEffect> {
        if self.presets.is_empty() {
            ui.label(RichText::new("No JSON presets found in custom-effects/.").color(TEXT_MUTED));
            return None;
        }

        let time_secs = ui.input(|i| i.time);
        let mut clicked = None;

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(8.0);
            for (idx, preset) in self.presets.iter().enumerate() {
                let is_active = active_effect.is_some_and(|active| active == preset);
                let name = preset.name.as_deref().unwrap_or("Preset");
                let colors = sample_effect_colors(preset, time_secs);
                let mode_label = if preset.should_loop {
                    format!("{} steps · Loop", preset.effect_steps.len())
                } else {
                    format!("{} steps · Once", preset.effect_steps.len())
                };

                let fill = if is_active { ACCENT_SOFT } else { BG_SURFACE_ALT };
                let stroke = if is_active { Stroke::new(1.5_f32, ACCENT_LEGION) } else { Stroke::new(1.0_f32, BORDER_SUBTLE) };

                let card = Frame::new()
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(142.0);
                        keyboard_preview::gradient_strip(ui, &colors, 10.0);
                        ui.add_space(5.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(name).strong().color(if is_active { Color32::WHITE } else { TEXT_PRIMARY }));
                        });
                        ui.label(RichText::new(mode_label).small().color(TEXT_MUTED));
                    });

                let resp = ui.interact(card.response.rect, ui.id().with(("preset-card", idx, name)), Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    clicked = Some(preset.clone());
                }
            }
        });

        clicked
    }
}

fn candidate_dirs() -> Vec<PathBuf> {
    [
        Some(PathBuf::from("custom-effects")),
        std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("custom-effects"))),
    ]
    .into_iter()
    .flatten()
    .filter(|p| Path::is_dir(p))
    .collect()
}

/// Samples a smooth preview `[u8; 12]` across a `CustomEffect`'s steps at `time_secs`.
pub fn sample_effect_colors(effect: &CustomEffect, time_secs: f64) -> [u8; 12] {
    if effect.effect_steps.is_empty() {
        return [0; 12];
    }
    if effect.effect_steps.len() == 1 {
        return effect.effect_steps[0].rgb_array;
    }

    let step_durations_ms: Vec<u64> = effect
        .effect_steps
        .iter()
        .map(|s| {
            let trans = match s.step_type {
                EffectType::Set => 0,
                EffectType::Transition => u64::from(s.steps).saturating_mul(s.delay_between_steps),
            };
            trans.saturating_add(s.sleep).max(120)
        })
        .collect();
    let total_ms: u64 = step_durations_ms.iter().sum::<u64>().max(1);
    let mut cursor = ((time_secs * 1000.0) as u64) % total_ms;

    for (idx, &dur) in step_durations_ms.iter().enumerate() {
        if cursor < dur {
            let cur = &effect.effect_steps[idx];
            let prev = &effect.effect_steps[(idx + effect.effect_steps.len() - 1) % effect.effect_steps.len()];
            return match cur.step_type {
                EffectType::Set => cur.rgb_array,
                EffectType::Transition => {
                    let trans_ms = u64::from(cur.steps).saturating_mul(cur.delay_between_steps).max(1);
                    let t = (cursor as f32 / trans_ms as f32).clamp(0.0, 1.0);
                    lerp_rgb_array(prev.rgb_array, cur.rgb_array, t)
                }
            };
        }
        cursor -= dur;
    }

    effect.effect_steps[0].rgb_array
}

fn lerp_rgb_array(a: [u8; 12], b: [u8; 12], t: f32) -> [u8; 12] {
    let mut out = [0u8; 12];
    for i in 0..12 {
        let av = f32::from(a[i]);
        let bv = f32::from(b[i]);
        out[i] = (av + (bv - av) * t).round().clamp(0.0, 255.0) as u8;
    }
    out
}
