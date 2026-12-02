use std::{process, thread, time::Duration};

#[cfg(not(target_os = "linux"))]
use device_query::{DeviceQuery, Keycode};
#[cfg(target_os = "linux")]
use std::{ffi::CString, os::raw::c_char, ptr};
#[cfg(target_os = "linux")]
use x11::xlib;

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
#[cfg(debug_assertions)]
use eframe::egui::style::DebugOptions;
use eframe::{
    egui::{CentralPanel, Context, CornerRadius, Frame, Layout, RichText, ScrollArea, Style, TopBottomPanel, ViewportCommand},
    emath::Align,
    epaint::{Color32, Vec2},
    CreationContext,
};

use egui_notify::Toasts;
use strum::IntoEnumIterator;
use tray_icon::menu::MenuEvent;

use crate::{
    cli::OutputType,
    enums::Effects,
    hotkey_service::{self, SharedSettings},
    hotkey_slots::{SlotTarget, SLOT_COUNT},
    manager::{self, custom_effect::CustomEffect, profile::Profile, show_effect_ui, zone_animation::ZoneAnimation, EffectManager, ManagerCreationError},
    persist::Settings,
    tray::{QUIT_ID, SHOW_ID},
    DENY_HIDING,
};

use self::{
    menu_bar::MenuBarState,
    saved_items::SavedItems,
    slot_manager::{SlotAction, SlotManager},
    style::Theme,
    zone_studio::{StudioAction, ZoneStudio},
};

mod keyboard_preview;
mod menu_bar;
mod modals;
mod saved_items;
mod slot_manager;
pub mod style;
mod zone_studio;

/// Shortcut that drives the slot cycle. Fn + Space is consumed by the keyboard
/// firmware on this laptop and never reaches Linux, so Super + Space is used.
pub const SHORTCUT_LABEL: &str = "Super + Space";

#[derive(Clone, Copy, PartialEq, Eq)]
enum MainTab {
    Controls,
    Slots,
    Studio,
}

pub struct App {
    instance_not_unique: bool,
    gui_tx: crossbeam_channel::Sender<GuiMessage>,
    gui_rx: crossbeam_channel::Receiver<GuiMessage>,

    has_tray: Arc<AtomicBool>,
    visible: Arc<AtomicBool>,

    manager: Option<EffectManager>,
    state_changed: bool,
    loaded_effect: LoadedEffect,
    current_profile: Profile,
    hotkey_cycle_index: Option<usize>,
    skip_hotkey_index_sync: bool,
    lighting_off: bool,
    hotkey_slots: [SlotTarget; SLOT_COUNT],
    zone_animations: Vec<ZoneAnimation>,
    /// Zone animation currently playing on the keyboard, if any.
    active_animation: Option<String>,
    /// Persisted state shared with the hotkey thread (source of truth for saving).
    shared: SharedSettings,
    /// Saved profile loaded into the Controls tab via a slot's Edit button.
    editing_profile: Option<String>,

    tab: MainTab,
    slot_manager: SlotManager,
    studio: ZoneStudio,

    menu_bar: MenuBarState,
    saved_items: SavedItems,
    global_rgb: [u8; 3],
    theme: Theme,
    toasts: Toasts,
}

pub enum GuiMessage {
    /// Cycle on the GUI thread (non-Linux listener).
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    CycleProfiles,
    /// The hotkey thread already changed the lighting; refresh from the shared settings.
    HotkeyApplied,
    Quit,
}

pub struct LoadedEffect {
    state: State,
    effect: CustomEffect,
}

impl Default for LoadedEffect {
    fn default() -> Self {
        Self::none()
    }
}

impl LoadedEffect {
    pub fn none() -> Self {
        Self {
            state: State::None,
            effect: CustomEffect::default(),
        }
    }

    pub fn queued(effect: CustomEffect) -> Self {
        Self { state: State::Queued, effect }
    }

    pub fn is_none(&self) -> bool {
        matches!(self.state, State::None)
    }

    pub fn is_queued(&self) -> bool {
        matches!(self.state, State::Queued)
    }

    pub fn is_playing(&self) -> bool {
        matches!(self.state, State::Playing)
    }
}

#[derive(Default)]
pub enum State {
    #[default]
    None,
    Queued,
    Playing,
}

impl App {
    pub fn new(output: OutputType, has_tray: Arc<AtomicBool>, visible: Arc<AtomicBool>) -> Self {
        let (gui_tx, gui_rx) = crossbeam_channel::unbounded::<GuiMessage>();

        let manager_result = EffectManager::new(manager::OperationMode::Gui);

        let instance_not_unique = if let Err(err) = &manager_result {
            &ManagerCreationError::InstanceAlreadyRunning == err.current_context()
        } else {
            false
        };

        let manager = manager_result.ok();

        let settings: Settings = Settings::load();
        let Settings {
            current_profile,
            profiles,
            effects,
            hotkey_cycle_index,
            lighting_off,
            hotkey_slots,
            zone_animations,
            active_animation,
        } = settings;

        let gui_tx_c = gui_tx.clone();
        // Default app state
        let mut app = Self {
            instance_not_unique,
            gui_tx,
            gui_rx,

            has_tray,
            visible,

            manager,
            state_changed: !lighting_off,
            loaded_effect: LoadedEffect::default(),
            current_profile,
            hotkey_cycle_index,
            skip_hotkey_index_sync: !lighting_off,
            lighting_off,
            hotkey_slots,
            zone_animations,
            active_animation: None,
            shared: Arc::new(std::sync::Mutex::new(Settings::default())),
            editing_profile: None,

            tab: MainTab::Controls,
            slot_manager: SlotManager::default(),
            studio: ZoneStudio::default(),

            menu_bar: MenuBarState::new(gui_tx_c),
            saved_items: SavedItems::new(profiles, effects),
            global_rgb: [0; 3],
            theme: Theme::default(),
            toasts: Toasts::default(),
        };

        let no_args = matches!(output, OutputType::NoArgs);
        // Update the state according to the option chosen by the user
        match output {
            OutputType::Profile(profile) => app.current_profile = profile,
            OutputType::Custom(effect) => app.loaded_effect = LoadedEffect::queued(effect),
            OutputType::NoArgs => {}
            OutputType::Exit => unreachable!("Exiting the app supersedes starting the GUI"),
        }

        if app.lighting_off {
            if let Some(manager) = app.manager.as_mut() {
                manager.turn_off();
            }
        } else if no_args {
            // Resume a zone animation that was playing when the app last ran.
            if let Some(animation) = active_animation.and_then(|name| app.zone_animations.iter().find(|a| a.name == name).cloned()) {
                app.state_changed = false;
                app.skip_hotkey_index_sync = false;
                app.play_animation(animation);
            }
        }

        // Apply the restored profile now: with a hidden window the first GUI frame may be late.
        if app.state_changed && app.loaded_effect.is_none() {
            if let Some(manager) = app.manager.as_mut() {
                manager.set_profile(app.current_profile.clone());
            }
            app.state_changed = false;
            app.skip_hotkey_index_sync = false;
        }

        app.push(false);
        app
    }

    pub fn init(self, cc: &CreationContext<'_>) -> Self {
        if !*DENY_HIDING {
            cc.egui_ctx.send_viewport_cmd(ViewportCommand::Visible(self.visible.load(Ordering::SeqCst)));
        }

        let egui_ctx = cc.egui_ctx.clone();
        let gui_tx = self.gui_tx.clone();
        let has_tray = self.has_tray.clone();

        std::thread::spawn(move || loop {
            if let Ok(event) = MenuEvent::receiver().recv() {
                if event.id == SHOW_ID {
                    egui_ctx.request_repaint();

                    egui_ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    egui_ctx.send_viewport_cmd(ViewportCommand::Focus);
                } else if event.id == QUIT_ID {
                    egui_ctx.request_repaint();

                    let _ = gui_tx.send(GuiMessage::Quit);
                    has_tray.store(false, Ordering::SeqCst);
                }
            }
        });

        let ctx = cc.egui_ctx.clone();
        let gui_tx_c = self.gui_tx.clone();
        #[cfg(target_os = "linux")]
        let (shared, handle) = (self.shared.clone(), self.manager.as_ref().map(|m| m.handle()));
        if self.manager.is_some() {
            #[cfg(target_os = "linux")]
            thread::spawn(move || {
                // Fn + Space is handled inside the keyboard firmware and never reaches Linux
                // (verified with evdev/hidraw/XI2 captures), so the cycle uses Super + Space.
                // XQueryKeymap reads global key state, so this works while the window is hidden
                // and does not need any key grab or input-device permission.
                let display = unsafe { xlib::XOpenDisplay(ptr::null()) };
                if display.is_null() {
                    eprintln!("Legion RGB: could not open X11 display; {SHORTCUT_LABEL} hotkey unavailable.");
                    return;
                }

                let keycode_of = |name: &str| -> usize {
                    let name = CString::new(name).unwrap();
                    unsafe { xlib::XKeysymToKeycode(display, xlib::XStringToKeysym(name.as_ptr())) as usize }
                };
                let space = keycode_of("space");
                let supers: Vec<usize> = ["Super_L", "Super_R"].into_iter().map(keycode_of).filter(|&k| k != 0).collect();
                // Kept for keyboards whose firmware does report the backlight key.
                let kbd_light = keycode_of("XF86KbdLightOnOff");
                if space == 0 || supers.is_empty() {
                    eprintln!("Legion RGB: Super/Space keys are not mapped in this X11 session; hotkey unavailable.");
                    unsafe {
                        xlib::XCloseDisplay(display);
                    }
                    return;
                }
                eprintln!("Legion RGB: listening for {SHORTCUT_LABEL}.");

                let is_down = |keymap: &[c_char; 32], code: usize| code != 0 && (keymap[code / 8] as u8 & (1u8 << (code % 8))) != 0;
                // Armed again only once the combination is fully released, plus a short guard
                // time, so one press is exactly one step.
                let mut armed = true;
                let mut last_fire = std::time::Instant::now() - Duration::from_secs(1);
                loop {
                    let mut keymap = [0 as c_char; 32];
                    unsafe {
                        xlib::XQueryKeymap(display, keymap.as_mut_ptr());
                    }

                    let combo = is_down(&keymap, space) && supers.iter().any(|&k| is_down(&keymap, k));
                    let pressed = combo || is_down(&keymap, kbd_light);
                    if pressed && armed && last_fire.elapsed() >= Duration::from_millis(250) {
                        armed = false;
                        last_fire = std::time::Instant::now();
                        // Cycle right here, independent of whether the GUI is drawing.
                        let result = {
                            let mut settings = shared.lock().unwrap();
                            let result = hotkey_service::cycle(&mut settings, handle.as_ref());
                            settings.save();
                            result
                        };
                        eprintln!("Legion RGB hotkey: {result}");
                        let _ = gui_tx_c.send(GuiMessage::HotkeyApplied);
                        ctx.request_repaint();
                    } else if !pressed && !is_down(&keymap, space) {
                        armed = true;
                    }
                    thread::sleep(Duration::from_millis(30));
                }
            });

            #[cfg(not(target_os = "linux"))]
            thread::spawn(move || {
                let state = device_query::DeviceState::new();
                let mut lock_switching = false;
                loop {
                    let keys = state.get_keys();
                    if keys.contains(&Keycode::LMeta) && keys.contains(&Keycode::RAlt) {
                        if !lock_switching {
                            let _ = gui_tx_c.send(GuiMessage::CycleProfiles);
                            ctx.request_repaint();
                            lock_switching = true;
                        }
                    } else {
                        lock_switching = false;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
            });
        }

        self.configure_style(&cc.egui_ctx);

        self
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &eframe::egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(message) = self.gui_rx.try_recv() {
            match message {
                GuiMessage::CycleProfiles => self.cycle_profiles(),
                GuiMessage::HotkeyApplied => self.pull(),
                GuiMessage::Quit => self.exit_app(),
            }
        }

        // Show active toast messages
        self.toasts.show(ctx);

        if *DENY_HIDING && !self.visible.load(Ordering::SeqCst) {
            self.visible.store(true, Ordering::SeqCst);
            self.toasts
                .warning("Window hiding is currently not supported.\nSee https://github.com/4JX/L5P-Keyboard-RGB/issues/181")
                .duration(None);
        }

        if self.instance_not_unique && modals::unique_instance(ctx) {
            self.exit_app();
        }

        if !self.instance_not_unique && self.manager.is_none() && modals::manager_error(ctx) {
            self.exit_app();
        }

        TopBottomPanel::top("top-panel").show(ctx, |ui| {
            self.menu_bar
                .show(ctx, ui, &mut self.current_profile, &mut self.loaded_effect, &mut self.state_changed, &mut self.toasts);
        });

        CentralPanel::default()
            .frame(Frame::new().inner_margin(self.theme.spacing.large).fill(self.theme.glass_fill()))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for (tab, label) in [(MainTab::Controls, "🎨 Effects & Profiles"), (MainTab::Slots, "⌨ Shortcut Slots"), (MainTab::Studio, "🎞 Zone Animation Studio")] {
                        ui.selectable_value(&mut self.tab, tab, RichText::new(label).heading());
                    }
                });
                ui.separator();
                match self.tab {
                    MainTab::Controls => {
                        self.show_editing_banner(ui);
                        ui.style_mut().spacing.item_spacing = Vec2::splat(self.theme.spacing.large);
                        self.show_ui_elements(ctx, ui);
                    }
                    MainTab::Slots => self.show_slots_tab(ui),
                    MainTab::Studio => self.show_studio_tab(ui),
                }
            });

        if self.state_changed {
            self.update_state();
        }

        // Saved profiles / custom effects added or removed in the list: share and persist them,
        // so the hotkey thread never cycles to an item that only exists on screen.
        let catalog_changed = {
            let shared = self.shared.lock().unwrap();
            shared.profiles != self.saved_items.profiles || shared.effects != self.saved_items.custom_effects
        };
        if catalog_changed {
            self.save_settings();
        }

        self.handle_close_request(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_settings();

        self.visible.store(false, Ordering::SeqCst);

        if let Some(manager) = self.manager.take() {
            manager.shutdown();
        }
    }
}

impl App {
    fn configure_style(&self, ctx: &Context) {
        let style = Style {
            // text_styles: text_utils::default_text_styles(),
            visuals: self.theme.visuals.clone(),
            #[cfg(debug_assertions)]
            debug: DebugOptions {
                debug_on_hover: false,
                debug_on_hover_with_all_modifiers: false,
                hover_shows_next: false,
                show_expand_width: false,
                show_expand_height: false,
                show_resize: false,
                show_interactive_widgets: false,
                show_widget_hits: false,
                show_unaligned: false,
            },
            ..Style::default()
        };

        // ctx.set_fonts(text_utils::get_font_def());
        ctx.set_style(style);
    }

    fn exit_app(&mut self) {
        use eframe::App;

        self.on_exit(None);

        process::exit(0);
    }

    /// GUI-thread cycle (used by the non-Linux listener).
    fn cycle_profiles(&mut self) {
        self.push(false);
        let handle = self.manager.as_ref().map(|m| m.handle());
        let result = {
            let mut settings = self.shared.lock().unwrap();
            let result = hotkey_service::cycle(&mut settings, handle.as_ref());
            settings.save();
            result
        };
        eprintln!("Legion RGB hotkey: {result}");
        self.pull();
    }

    /// Play a slot now (Apply button) and record it as the current cycle position.
    fn apply_slot(&mut self, index: usize) {
        self.push(false);
        let handle = self.manager.as_ref().map(|m| m.handle());
        let result = {
            let mut settings = self.shared.lock().unwrap();
            let result = hotkey_service::apply_slot(&mut settings, index, handle.as_ref());
            if result.is_ok() {
                settings.save();
            }
            result
        };
        match result {
            Ok(_) => self.pull(),
            Err(e) => {
                self.toasts.error(e);
            }
        }
    }

    fn play_animation(&mut self, animation: ZoneAnimation) {
        self.loaded_effect.state = State::None;
        self.lighting_off = false;
        self.active_animation = Some(animation.name.clone());
        if let Some(manager) = self.manager.as_ref() {
            manager.zone_animation(animation);
        }
    }

    /// Copy this window's state into the shared settings, optionally writing it to disk.
    fn push(&self, save_to_disk: bool) {
        let mut shared = self.shared.lock().unwrap();
        *shared = Settings {
            profiles: self.saved_items.profiles.clone(),
            effects: self.saved_items.custom_effects.clone(),
            current_profile: self.current_profile.clone(),
            hotkey_cycle_index: self.hotkey_cycle_index,
            lighting_off: self.lighting_off,
            hotkey_slots: self.hotkey_slots.clone(),
            zone_animations: self.zone_animations.clone(),
            active_animation: self.active_animation.clone(),
        };
        if save_to_disk {
            shared.save();
        }
    }

    /// Adopt the lighting state the hotkey thread (or a shared apply) just set.
    fn pull(&mut self) {
        let shared = self.shared.lock().unwrap();
        self.current_profile = shared.current_profile.clone();
        self.hotkey_cycle_index = shared.hotkey_cycle_index;
        self.lighting_off = shared.lighting_off;
        self.active_animation = shared.active_animation.clone();
        self.loaded_effect.state = State::None;
        self.state_changed = false;
        self.skip_hotkey_index_sync = false;
    }

    fn save_settings(&self) {
        self.push(true);
    }

    fn show_ui_elements(&mut self, ctx: &Context, ui: &mut eframe::egui::Ui) {
        ui.with_layout(Layout::left_to_right(Align::Center).with_cross_justify(true), |ui| {
            ui.vertical(|ui| {
                let can_tweak_colors = self.current_profile.effect.takes_color_array() && self.loaded_effect.is_none();

                let res = ui.add_enabled_ui(can_tweak_colors, |ui| {
                    ui.style_mut().spacing.item_spacing = Vec2::splat(self.theme.spacing.medium);
                    let response = ui.horizontal(|ui| {
                        ui.style_mut().spacing.interact_size = Vec2::new(70.0, 50.0);

                        for i in 0..4 {
                            self.state_changed |= ui.color_edit_button_srgb(&mut self.current_profile.rgb_zones[i].rgb).changed();
                        }
                    });

                    ui.style_mut().spacing.interact_size = Vec2::new(response.response.rect.width(), 30.0);
                    if ui.color_edit_button_srgb(&mut self.global_rgb).changed() {
                        for i in 0..4 {
                            self.current_profile.rgb_zones[i].rgb = self.global_rgb;
                        }
                        self.state_changed = true;
                    }

                    response.response
                });

                ui.set_width(res.inner.rect.width());

                self.show_effect_ui(ui);

                self.saved_items.show(ctx, ui, &mut self.current_profile, &mut self.loaded_effect, &self.theme, &mut self.state_changed);
            });

            ui.vertical_centered_justified(|ui| {
                if self.loaded_effect.is_playing() && ui.button("Stop custom effect").clicked() {
                    self.loaded_effect.state = State::None;
                    self.state_changed = true;
                }

                Frame {
                    corner_radius: CornerRadius::same(self.theme.glass_radius() as u8),
                    fill: self.theme.glass_fill(),
                    stroke: self.theme.glass_stroke(),
                    ..Frame::default()
                }
                .show(ui, |ui| {
                    ui.style_mut().spacing.item_spacing = self.theme.spacing.default;
                    ScrollArea::vertical().show(ui, |ui| {
                        ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                            for val in Effects::iter() {
                                let text: &'static str = val.into();
                                if ui.selectable_value(&mut self.current_profile.effect, val, text).clicked() {
                                    self.state_changed = true;
                                    self.loaded_effect.state = State::None;
                                }
                            }
                        });
                    });
                });
            });
        });
    }

    fn show_editing_banner(&mut self, ui: &mut eframe::egui::Ui) {
        let Some(name) = self.editing_profile.clone() else { return };
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Editing saved profile '{name}'")).strong());
            if ui.button("💾 Save changes").clicked() {
                let mut updated = self.current_profile.clone();
                updated.name = Some(name.clone());
                if let Some(slot) = self.saved_items.profiles.iter_mut().find(|p| p.name.as_deref() == Some(name.as_str())) {
                    *slot = updated.clone();
                    self.current_profile = updated;
                    self.save_settings();
                    self.toasts.success(format!("Saved '{name}'"));
                } else {
                    self.toasts.error(format!("Profile '{name}' no longer exists"));
                }
                self.editing_profile = None;
            }
            if ui.button("Done").clicked() {
                self.editing_profile = None;
            }
        });
    }

    fn show_slots_tab(&mut self, ui: &mut eframe::egui::Ui) {
        let action = self.slot_manager.show(
            ui,
            &self.hotkey_slots,
            &self.saved_items.profiles,
            &self.zone_animations,
            self.hotkey_cycle_index,
            self.lighting_off,
            SHORTCUT_LABEL,
        );
        match action {
            Some(SlotAction::Save(slots)) => {
                self.hotkey_slots = slots;
                // Re-derive the position: the slot that was active may now hold something else.
                self.hotkey_cycle_index = self.hotkey_slots.iter().position(|slot| match slot {
                    SlotTarget::Profile(n) => self.active_animation.is_none() && self.current_profile.name.as_deref() == Some(n.as_str()),
                    SlotTarget::Animation(n) => self.active_animation.as_deref() == Some(n.as_str()),
                    SlotTarget::Empty => false,
                });
                self.save_settings();
                self.toasts.success("Shortcut slots saved");
            }
            Some(SlotAction::Apply(index, target)) => {
                // Apply what is shown in the row, even if the slot edits are not saved yet.
                if self.hotkey_slots[index] != target {
                    let saved = std::mem::replace(&mut self.hotkey_slots[index], target);
                    self.apply_slot(index);
                    self.hotkey_slots[index] = saved;
                    self.hotkey_cycle_index = None;
                    self.push(true);
                } else {
                    self.apply_slot(index);
                }
            }
            Some(SlotAction::EditProfile(name)) => {
                if let Some(profile) = self.saved_items.profiles.iter().find(|p| p.name.as_deref() == Some(name.as_str())).cloned() {
                    self.current_profile = profile;
                    self.loaded_effect.state = State::None;
                    self.state_changed = true;
                    self.editing_profile = Some(name);
                    self.tab = MainTab::Controls;
                }
            }
            Some(SlotAction::EditAnimation(name)) => {
                if let Some(animation) = self.zone_animations.iter().find(|a| a.name == name) {
                    self.studio.open(animation);
                    self.tab = MainTab::Studio;
                }
            }
            None => {}
        }
        ui.add_space(8.0);
        ui.small("Fn + Space itself is handled by the keyboard firmware and is not visible to Linux, so it cannot trigger this cycle.");
    }

    fn show_studio_tab(&mut self, ui: &mut eframe::egui::Ui) {
        ui.small("This keyboard has 4 RGB zones (hardware limit). Each frame sets one colour per zone; single keys or text cannot be lit.");
        match self.studio.show(ui, &mut self.zone_animations, &mut self.hotkey_slots, &mut self.toasts) {
            Some(StudioAction::Apply(animation)) => {
                // An unsaved draft can be applied but will not be resumed after a restart.
                let saved = self.zone_animations.iter().any(|a| a == &animation);
                self.play_animation(animation);
                if !saved {
                    self.active_animation = None;
                }
                self.hotkey_cycle_index = None;
                self.save_settings();
            }
            Some(StudioAction::Persist) => {
                self.slot_manager.reset();
                self.save_settings();
            }
            None => {}
        }
    }

    fn show_effect_ui(&mut self, ui: &mut eframe::egui::Ui) {
        ui.add_enabled_ui(self.loaded_effect.is_none(), |ui| {
            show_effect_ui(ui, &mut self.current_profile, &mut self.state_changed, &self.theme);
        });
    }

    fn update_state(&mut self) {
        if self.skip_hotkey_index_sync {
            self.skip_hotkey_index_sync = false;
        } else {
            // Manual selection: keep the cycle position in step with the chosen profile.
            self.hotkey_cycle_index = self
                .hotkey_slots
                .iter()
                .position(|slot| matches!(slot, SlotTarget::Profile(n) if self.current_profile.name.as_deref() == Some(n.as_str())));
        }
        self.lighting_off = false;
        self.active_animation = None;
        self.push(false);

        if let Some(manager) = self.manager.as_mut() {
            if self.loaded_effect.is_none() {
                manager.set_profile(self.current_profile.clone());
            } else if self.loaded_effect.is_queued() {
                self.loaded_effect.state = State::Playing;

                let effect = self.loaded_effect.effect.clone();
                manager.custom_effect(effect);
            }
        }

        self.state_changed = false;
    }

    fn handle_close_request(&mut self, ctx: &Context) {
        if ctx.input(|i| i.viewport().close_requested()) && !*DENY_HIDING {
            if self.has_tray.load(Ordering::Relaxed) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            } else {
                // Close normally
            }
        }
    }
}
