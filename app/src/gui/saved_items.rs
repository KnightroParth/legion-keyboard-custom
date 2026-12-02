use eframe::egui::{Context, CornerRadius, Frame, RichText, ScrollArea, Ui};
use egui_modal::Modal;

use crate::manager::{custom_effect::CustomEffect, profile::Profile, zone_animation::ZoneAnimation};

use super::{style::Theme, LoadedEffect, State};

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
        ui.selectable_value(&mut self.tab, Tab::Profiles, RichText::new("Profiles").heading());
        ui.selectable_value(&mut self.tab, Tab::CustomEffects, RichText::new("Custom Effects").heading());

        let profile_modal = self.setup_profile_modal(ctx, current_profile);
        let effect_modal = self.setup_effect_modal(ctx, loaded_effect);

        match self.tab {
            Tab::Profiles => {
                if ui.button("+").clicked() {
                    self.new_item_name.clear();
                    profile_modal.open();
                }
                if ui.button("-").clicked() {
                    self.profiles.retain(|prof| prof != current_profile);
                }
            }
            Tab::CustomEffects => {
                if loaded_effect.is_playing() && ui.button("+").clicked() {
                    self.new_item_name.clear();
                    effect_modal.open();
                }

                if ui.button("-").clicked() {
                    self.custom_effects.retain(|effect| effect != &loaded_effect.effect);
                }
            }
        }
    }

    /// Shows the saved profiles (followed by the zone animations) or the custom effects.
    /// Returns the zone animation the user clicked, if any.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self, ctx: &Context, ui: &mut Ui, current_profile: &mut Profile, loaded_effect: &mut LoadedEffect, theme: &Theme, changed: &mut bool, animations: &[ZoneAnimation],
        active_animation: Option<&str>,
    ) -> Option<ZoneAnimation> {
        let mut clicked_animation = None;
        ui.scope(|ui: &mut Ui| {
            ui.style_mut().spacing.item_spacing = theme.spacing.default;

            ui.horizontal(|ui| {
                self.show_header(ctx, ui, current_profile, loaded_effect);
            });

            Frame {
                corner_radius: CornerRadius::same(theme.glass_radius() as u8),
                fill: theme.glass_fill(),
                stroke: theme.glass_stroke(),
                ..Frame::default()
            }
            .show(ui, |ui| {
                ui.set_height(ui.available_height());

                ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| match self.tab {
                    Tab::Profiles => {
                        if self.profiles.is_empty() && animations.is_empty() {
                            ui.centered_and_justified(|ui| ui.label("No profiles added"));
                        } else {
                            ui.horizontal_wrapped(|ui| {
                                for prof in self.profiles.iter() {
                                    let name = prof.name.as_deref().unwrap_or("Unnamed");
                                    let selected = active_animation.is_none() && current_profile == prof;
                                    if ui.selectable_label(selected, name).clicked() {
                                        *current_profile = prof.clone();
                                        *changed = true;
                                        loaded_effect.state = State::None;
                                    };
                                }
                            });
                            if !animations.is_empty() {
                                ui.add_space(6.0);
                                ui.label(RichText::new("Zone animations (edit in the Zone Animation Studio tab)").small().weak());
                                ui.horizontal_wrapped(|ui| {
                                    for animation in animations {
                                        let selected = active_animation == Some(animation.name.as_str());
                                        if ui.selectable_label(selected, format!("🎞 {}", animation.name)).clicked() {
                                            clicked_animation = Some(animation.clone());
                                        }
                                    }
                                });
                            }
                        }
                    }
                    Tab::CustomEffects => {
                        if self.custom_effects.is_empty() {
                            ui.centered_and_justified(|ui| ui.label("No custom effects added"));
                        } else {
                            ui.horizontal_wrapped(|ui| {
                                for effect in self.custom_effects.iter() {
                                    let name = effect.name.as_deref().unwrap_or("Unnamed");
                                    if ui.selectable_value(&mut loaded_effect.effect, effect.clone(), name).clicked() {
                                        *changed = true;
                                        loaded_effect.effect = effect.clone();
                                        loaded_effect.state = State::Queued;
                                    };
                                }
                            });
                        }
                    }
                });
            });
        });
        clicked_animation
    }
}
