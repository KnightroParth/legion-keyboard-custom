use eframe::egui::{self, Color32, Context, CornerRadius, Frame, Margin, RichText, ScrollArea, Sense, Stroke, Ui, Vec2};
use egui_modal::Modal;

use crate::manager::{custom_effect::CustomEffect, profile::Profile, zone_animation::ZoneAnimation};

use super::{
    keyboard_preview,
    presets::sample_effect_colors,
    style::{SpacingStyle, ACCENT_LEGION, ACCENT_SOFT, BG_SURFACE_ALT, BORDER_SUBTLE, TEXT_MUTED, TEXT_PRIMARY},
    LoadedEffect, State,
};

#[derive(Clone)]
pub struct SavedItems {
    pub custom_effects: Vec<CustomEffect>,
    pub profiles: Vec<Profile>,

    tab: Tab,
    new_item_name: String,
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub enum Tab {
    Profiles,
    CustomEffects,
}

impl SavedItems {
    pub fn new(profiles: Vec<Profile>, custom_effects: Vec<CustomEffect>) -> Self {
        Self {
            profiles,
            custom_effects,
            tab: Tab::Profiles,
            new_item_name: String::default(),
        }
    }

    fn setup_modal<T: Clone>(
        ctx: &Context, id_source: &str, item_name: &str, new_item_name: &mut String, items: &mut Vec<T>, current_item: &mut T, item_name_extractor: fn(&T) -> Option<String>,
        item_name_setter: fn(&mut T, String),
    ) -> Modal {
        let modal = Modal::new(ctx, id_source);

        modal.show(|ui| {
            modal.title(ui, item_name);
            modal.frame(ui, |ui| {
                ui.text_edit_singleline(new_item_name);
            });

            modal.buttons(ui, |ui| {
                let is_empty = new_item_name.is_empty();
                let name_not_unique = items.iter().any(|item| item_name_extractor(item) == Some(new_item_name.clone()));

                modal.button(ui, "Cancel");

                ui.add_enabled_ui(!is_empty && !name_not_unique, |ui| {
                    if modal.button(ui, "Save").clicked() {
                        item_name_setter(current_item, new_item_name.clone());
                        items.push(current_item.clone());
                    };
                });

                if is_empty {
                    ui.label("You must enter a name");
                } else if name_not_unique {
                    ui.label("Name already in use");
                }
            });
        });

        modal
    }

    pub fn setup_profile_modal(&mut self, ctx: &Context, current_profile: &mut Profile) -> Modal {
        Self::setup_modal(
            ctx,
            "profile_modal",
            "Enter the name of the profile",
            &mut self.new_item_name,
            &mut self.profiles,
            current_profile,
            |prof| prof.name.clone(),
            |prof, name| prof.name = Some(name),
        )
    }

    pub fn setup_effect_modal(&mut self, ctx: &Context, loaded_effect: &mut LoadedEffect) -> Modal {
        Self::setup_modal(
            ctx,
            "effect_modal",
            "Enter the name of the custom effect",
            &mut self.new_item_name,
            &mut self.custom_effects,
            &mut loaded_effect.effect,
            |effect| effect.name.clone(),
            |effect, name| effect.name = Some(name),
        )
    }

    pub fn show_header(&mut self, ctx: &Context, ui: &mut Ui, current_profile: &mut Profile, loaded_effect: &mut LoadedEffect) {
        ui.selectable_value(&mut self.tab, Tab::Profiles, RichText::new("Saved Profiles & Animations").strong());
        ui.selectable_value(&mut self.tab, Tab::CustomEffects, RichText::new("Saved Custom Effects").strong());

        let profile_modal = self.setup_profile_modal(ctx, current_profile);
        let effect_modal = self.setup_effect_modal(ctx, loaded_effect);

        match self.tab {
            Tab::Profiles => {
                if ui.button("+ Save Current").clicked() {
                    self.new_item_name.clear();
                    profile_modal.open();
                }
                if ui.button("- Delete").clicked() {
                    self.profiles.retain(|prof| prof != current_profile);
                }
            }
            Tab::CustomEffects => {
                if loaded_effect.is_playing() && ui.button("+ Save Playing").clicked() {
                    self.new_item_name.clear();
                    effect_modal.open();
                }

                if ui.button("- Delete").clicked() {
                    self.custom_effects.retain(|effect| effect != &loaded_effect.effect);
                }
            }
        }
    }

    /// Shows the saved profiles (followed by the zone animations) or the saved custom effects.
    /// Returns the zone animation the user clicked, if any.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self, ctx: &Context, ui: &mut Ui, current_profile: &mut Profile, loaded_effect: &mut LoadedEffect, spacing: &SpacingStyle, changed: &mut bool, animations: &[ZoneAnimation],
        active_animation: Option<&str>,
    ) -> Option<ZoneAnimation> {
        let mut clicked_animation = None;
        let time_secs = ui.input(|i| i.time);
        ui.scope(|ui: &mut Ui| {
            ui.style_mut().spacing.item_spacing = spacing.default;

            ui.horizontal(|ui| {
                self.show_header(ctx, ui, current_profile, loaded_effect);
            });

            ui.add_space(4.0);

            ScrollArea::vertical().max_height(155.0).auto_shrink([false, true]).show(ui, |ui| match self.tab {
                Tab::Profiles => {
                    if self.profiles.is_empty() && animations.is_empty() {
                        ui.label(RichText::new("No saved profiles yet — click '+ Save Current' above.").color(TEXT_MUTED));
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                            for (idx, prof) in self.profiles.iter().enumerate() {
                                let name = prof.name.as_deref().unwrap_or("Unnamed");
                                let selected = active_animation.is_none() && loaded_effect.is_none() && current_profile == prof;
                                let fill = if selected { ACCENT_SOFT } else { BG_SURFACE_ALT };
                                let stroke = if selected { Stroke::new(1.5_f32, ACCENT_LEGION) } else { Stroke::new(1.0_f32, BORDER_SUBTLE) };
                                let card = Frame::new()
                                    .fill(fill)
                                    .stroke(stroke)
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            keyboard_preview::swatches(ui, &prof.rgb_array(), 10.0);
                                            ui.label(RichText::new(name).color(if selected { Color32::WHITE } else { TEXT_PRIMARY }));
                                        });
                                    });
                                let resp = ui.interact(card.response.rect, ui.id().with(("saved-profile", idx, name)), Sense::click());
                                if resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if resp.clicked() {
                                    *current_profile = prof.clone();
                                    *changed = true;
                                    loaded_effect.state = State::None;
                                }
                            }
                        });
                        if !animations.is_empty() {
                            ui.add_space(8.0);
                            ui.label(RichText::new("Zone animations (edit in Zone Animation Studio)").small().color(TEXT_MUTED));
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                                for (idx, animation) in animations.iter().enumerate() {
                                    let selected = active_animation == Some(animation.name.as_str());
                                    let fill = if selected { ACCENT_SOFT } else { BG_SURFACE_ALT };
                                    let stroke = if selected { Stroke::new(1.5_f32, ACCENT_LEGION) } else { Stroke::new(1.0_f32, BORDER_SUBTLE) };
                                    let (sample_colors, _) = animation.sample((time_secs * 1000.0) as u64);
                                    let card = Frame::new()
                                        .fill(fill)
                                        .stroke(stroke)
                                        .corner_radius(CornerRadius::same(7))
                                        .inner_margin(Margin::symmetric(8, 6))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                keyboard_preview::swatches(ui, &sample_colors, 10.0);
                                                ui.label(RichText::new(format!("🎞 {}", animation.name)).color(if selected { Color32::WHITE } else { TEXT_PRIMARY }));
                                            });
                                        });
                                    let resp = ui.interact(card.response.rect, ui.id().with(("saved-anim", idx, &animation.name)), Sense::click());
                                    if resp.hovered() {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if resp.clicked() {
                                        clicked_animation = Some(animation.clone());
                                    }
                                }
                            });
                        }
                    }
                }
                Tab::CustomEffects => {
                    if self.custom_effects.is_empty() {
                        ui.label(RichText::new("No saved custom effects yet.").color(TEXT_MUTED));
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                            for (idx, effect) in self.custom_effects.iter().enumerate() {
                                let name = effect.name.as_deref().unwrap_or("Unnamed");
                                let selected = loaded_effect.is_playing() && &loaded_effect.effect == effect;
                                let fill = if selected { ACCENT_SOFT } else { BG_SURFACE_ALT };
                                let stroke = if selected { Stroke::new(1.5_f32, ACCENT_LEGION) } else { Stroke::new(1.0_f32, BORDER_SUBTLE) };
                                let colors = sample_effect_colors(effect, time_secs);
                                let card = Frame::new()
                                    .fill(fill)
                                    .stroke(stroke)
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            keyboard_preview::swatches(ui, &colors, 10.0);
                                            ui.label(RichText::new(name).color(if selected { Color32::WHITE } else { TEXT_PRIMARY }));
                                        });
                                    });
                                let resp = ui.interact(card.response.rect, ui.id().with(("saved-effect", idx, name)), Sense::click());
                                if resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if resp.clicked() {
                                    *changed = true;
                                    loaded_effect.effect = effect.clone();
                                    loaded_effect.state = State::Queued;
                                }
                            }
                        });
                    }
                }
            });
        });
        clicked_animation
    }
}
