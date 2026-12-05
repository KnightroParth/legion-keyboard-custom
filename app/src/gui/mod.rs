use std::{process, thread, time::Duration};

#[cfg(not(target_os = "linux"))]
use device_query::{DeviceQuery, Keycode};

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
use tray_icon::{menu::MenuEvent, MouseButton, MouseButtonState, TrayIconEvent};

use crate::{
    cli::OutputType,
    enums::Effects,
    hotkey_service::{self, KeyboardBrightness, SharedSettings},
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

/// Shortcut that drives the slot cycle (see `shortcut_listener`).
#[cfg(target_os = "linux")]
pub use crate::shortcut_listener::SHORTCUT_LABEL;
#[cfg(not(target_os = "linux"))]
pub const SHORTCUT_LABEL: &str = "Left Meta + Right Alt";

/// Take the keyboard; if the background daemon holds it, ask it to hand over.
fn acquire_manager() -> error_stack::Result<EffectManager, ManagerCreationError> {
    let first = EffectManager::new(manager::OperationMode::Gui);
    #[cfg(target_os = "linux")]
    {
        let busy = |r: &error_stack::Result<EffectManager, ManagerCreationError>| r.as_ref().err().is_some_and(|e| *e.current_context() == ManagerCreationError::InstanceAlreadyRunning);
        if busy(&first) {
            let request = crate::daemon::request_path();
            if std::fs::write(&request, b"").is_ok() {
                let mut result = first;
                for _ in 0..25 {
                    thread::sleep(Duration::from_millis(200));
                    result = EffectManager::new(manager::OperationMode::Gui);
                    if !busy(&result) {
                        break;
                    }
                }
                // Nobody took the request (e.g. another window owns the keyboard): withdraw it.
                let _ = std::fs::remove_file(&request);
                return result;
            }
        }
    }
    first
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MainTab {
    Controls,
    Slots,
    Studio,
}

#[cfg(target_os = "windows")]
mod win_window {
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt};

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumThreadWindows(
            dw_thread_id: u32,
            lp_fn: unsafe extern "system" fn(*mut core::ffi::c_void, isize) -> i32,
            l_param: isize,
        ) -> i32;
        fn GetWindowTextW(h_wnd: *mut core::ffi::c_void, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> *mut core::ffi::c_void;
        fn ShowWindow(h_wnd: *mut core::ffi::c_void, n_cmd_show: i32) -> i32;
        fn IsIconic(h_wnd: *mut core::ffi::c_void) -> i32;
        fn GetForegroundWindow() -> *mut core::ffi::c_void;
        fn GetWindowThreadProcessId(h_wnd: *mut core::ffi::c_void, lpdw_process_id: *mut u32) -> u32;
        fn AttachThreadInput(id_attach: u32, id_attach_to: u32, f_attach: i32) -> i32;
        fn BringWindowToTop(h_wnd: *mut core::ffi::c_void) -> i32;
        fn SetForegroundWindow(h_wnd: *mut core::ffi::c_void) -> i32;
        fn PostMessageW(h_wnd: *mut core::ffi::c_void, msg: u32, w_param: usize, l_param: isize) -> i32;
    }

    const WM_CLOSE: u32 = 0x0010;

    unsafe extern "system" fn enum_thread_window_cb(hwnd: *mut core::ffi::c_void, l_param: isize) -> i32 {
        let mut buf = [0u16; 64];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len > 0 {
            let title = String::from_utf16_lossy(&buf[..len as usize]);
            if title == "Legion RGB" {
                let target = l_param as *mut isize;
                *target = hwnd as isize;
                return 0;
            }
        }
        1
    }

    pub fn find_main_hwnd() -> isize {
        let mut hwnd: isize = 0;
        unsafe {
            let tid = GetCurrentThreadId();
            EnumThreadWindows(tid, enum_thread_window_cb, (&mut hwnd as *mut isize) as isize);
            if hwnd == 0 {
                let title: Vec<u16> = OsStr::new("Legion RGB").encode_wide().chain(std::iter::once(0)).collect();
                hwnd = FindWindowW(std::ptr::null(), title.as_ptr()) as isize;
            }
        }
        hwnd
    }

    pub fn set_visible(hwnd_raw: isize, visible: bool) {
        let hwnd = if hwnd_raw != 0 {
            hwnd_raw as *mut core::ffi::c_void
        } else {
            find_main_hwnd() as *mut core::ffi::c_void
        };
        if hwnd.is_null() {
            return;
        }

        unsafe {
            if visible {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, 9); // SW_RESTORE
                } else {
                    ShowWindow(hwnd, 5); // SW_SHOW
                }

                let fg_hwnd = GetForegroundWindow();
                let fg_tid = if !fg_hwnd.is_null() {
                    GetWindowThreadProcessId(fg_hwnd, std::ptr::null_mut())
                } else {
                    0
                };
                let cur_tid = GetCurrentThreadId();
                let attached = fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, 1) != 0;

                BringWindowToTop(hwnd);
                SetForegroundWindow(hwnd);

                if attached {
                    AttachThreadInput(cur_tid, fg_tid, 0);
                }
            } else {
                ShowWindow(hwnd, 0); // SW_HIDE
            }
        }
    }

    pub fn request_close(hwnd_raw: isize) {
        let hwnd = if hwnd_raw != 0 {
            hwnd_raw as *mut core::ffi::c_void
        } else {
            find_main_hwnd() as *mut core::ffi::c_void
        };
        if !hwnd.is_null() {
            unsafe {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
    }
}

pub struct App {
    instance_not_unique: bool,
    gui_tx: crossbeam_channel::Sender<GuiMessage>,
    gui_rx: crossbeam_channel::Receiver<GuiMessage>,

    has_tray: Arc<AtomicBool>,
    visible: Arc<AtomicBool>,
    exited: Arc<AtomicBool>,
    #[cfg(target_os = "windows")]
    win_hwnd: isize,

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
    keyboard_brightness: KeyboardBrightness,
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

        let manager_result = acquire_manager();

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
            keyboard_brightness,
        } = settings;
        keyboard_brightness.apply();

        let gui_tx_c = gui_tx.clone();
        // Default app state
        let mut app = Self {
            instance_not_unique,
            gui_tx,
            gui_rx,

            has_tray,
            visible,
            exited: Arc::new(AtomicBool::new(false)),
            #[cfg(target_os = "windows")]
            win_hwnd: 0,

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
            keyboard_brightness,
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
            OutputType::Profile(profile) => {
                app.current_profile = profile;
                app.lighting_off = false;
                app.state_changed = true;
                app.skip_hotkey_index_sync = false;
            }
            OutputType::Custom(effect) => {
                app.loaded_effect = LoadedEffect::queued(effect);
                app.lighting_off = false;
                app.state_changed = true;
                app.skip_hotkey_index_sync = false;
            }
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

        // Apply the restored profile or CLI custom effect now: with a hidden window the first GUI frame may be late.
        if app.state_changed {
            app.update_state();
        } else {
            app.push(false);
        }
        app
    }

    pub fn init(mut self, cc: &CreationContext<'_>) -> Self {
        #[cfg(target_os = "windows")]
        {
            self.win_hwnd = win_window::find_main_hwnd();
            if !self.visible.load(Ordering::SeqCst) {
                win_window::set_visible(self.win_hwnd, false);
            }
        }
        #[cfg(not(target_os = "windows"))]
        if !*DENY_HIDING {
            cc.egui_ctx.send_viewport_cmd(ViewportCommand::Visible(self.visible.load(Ordering::SeqCst)));
        }

        enum TrayAction {
            Show,
            Quit,
        }

        let (tray_tx, tray_rx) = crossbeam_channel::unbounded::<TrayAction>();

        let menu_tx = tray_tx.clone();
        std::thread::spawn(move || loop {
            if let Ok(event) = MenuEvent::receiver().recv() {
                if event.id == SHOW_ID {
                    let _ = menu_tx.send(TrayAction::Show);
                } else if event.id == QUIT_ID {
                    let _ = menu_tx.send(TrayAction::Quit);
                }
            }
        });

        let icon_tx = tray_tx;
        std::thread::spawn(move || loop {
            if let Ok(event) = TrayIconEvent::receiver().recv() {
                match event {
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                    | TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    } => {
                        let _ = icon_tx.send(TrayAction::Show);
                    }
                    _ => {}
                }
            }
        });

        let egui_ctx = cc.egui_ctx.clone();
        let gui_tx = self.gui_tx.clone();
        let has_tray = self.has_tray.clone();
        let visible = self.visible.clone();
        let exited = self.exited.clone();
        let manager_handle = self.manager.as_ref().map(EffectManager::handle);
        #[cfg(target_os = "windows")]
        let win_hwnd = self.win_hwnd;

        std::thread::spawn(move || {
            while let Ok(action) = tray_rx.recv() {
                match action {
                    TrayAction::Show => {
                        visible.store(true, Ordering::SeqCst);
                        #[cfg(target_os = "windows")]
                        win_window::set_visible(win_hwnd, true);
                        egui_ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                        egui_ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                        egui_ctx.send_viewport_cmd(ViewportCommand::Focus);
                        egui_ctx.request_repaint();
                    }
                    TrayAction::Quit => {
                        has_tray.store(false, Ordering::SeqCst);
                        let _ = gui_tx.send(GuiMessage::Quit);
                        egui_ctx.send_viewport_cmd(ViewportCommand::Close);
                        #[cfg(target_os = "windows")]
                        win_window::request_close(win_hwnd);
                        egui_ctx.request_repaint();

                        // Give eframe a short window to wake up, save settings, drop the tray icon, and exit cleanly.
                        for _ in 0..15 {
                            if exited.load(Ordering::SeqCst) {
                                return;
                            }
                            thread::sleep(Duration::from_millis(20));
                        }

                        if let Some(ref handle) = manager_handle {
                            handle.shutdown();
                            thread::sleep(Duration::from_millis(60));
                        }
                        process::exit(0);
                    }
                }
            }
        });

        let ctx = cc.egui_ctx.clone();
        let gui_tx_c = self.gui_tx.clone();
        let (shared, handle) = (self.shared.clone(), self.manager.as_ref().map(|m| m.handle()));
        if self.manager.is_some() {
            #[cfg(target_os = "linux")]
            thread::spawn(move || {
                let mut listener = match crate::shortcut_listener::ShortcutListener::open() {
                    Ok(l) => l,
                    Err(e) => {
                        eprintln!("Legion RGB: {e}; {SHORTCUT_LABEL} hotkey unavailable.");
                        return;
                    }
                };
                eprintln!("Legion RGB: listening for {SHORTCUT_LABEL}.");
                let osd = crate::osd::Osd::spawn();
                loop {
                    if let Some(shortcut) = listener.poll() {
                        // Act right here, independent of whether the GUI is drawing.
                        let result = {
                            let mut settings = shared.lock().unwrap();
                            let (result, popup) = match shortcut {
                                crate::shortcut_listener::Shortcut::Cycle => {
                                    let r = hotkey_service::cycle(&mut settings, handle.as_ref());
                                    (r, crate::osd::OsdContent::for_cycle(&settings))
                                }
                                crate::shortcut_listener::Shortcut::Brightness => {
                                    let r = hotkey_service::step_brightness(&mut settings, handle.as_ref());
                                    (r, crate::osd::OsdContent::for_brightness(&settings))
                                }
                            };
                            osd.show(popup);
                            settings.save();
                            result
                        };
                        eprintln!("Legion RGB hotkey: {result}");
                        let _ = gui_tx_c.send(GuiMessage::HotkeyApplied);
                        ctx.request_repaint();
                    }
                    thread::sleep(crate::shortcut_listener::POLL_INTERVAL);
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
                            let result = {
                                let mut settings = shared.lock().unwrap();
                                let result = hotkey_service::cycle(&mut settings, handle.as_ref());
                                settings.save();
                                result
                            };
                            eprintln!("Legion RGB hotkey: {result}");
                            let _ = gui_tx_c.send(GuiMessage::HotkeyApplied);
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
                GuiMessage::HotkeyApplied => self.pull(),
                GuiMessage::Quit => self.exit_app(ctx),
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
            self.exit_app(ctx);
        }

        if !self.instance_not_unique && self.manager.is_none() && modals::manager_error(ctx) {
            self.exit_app(ctx);
        }

        TopBottomPanel::top("top-panel").show(ctx, |ui| {
            self.menu_bar
                .show(ctx, ui, &mut self.current_profile, &mut self.loaded_effect, &mut self.state_changed, &mut self.toasts);
        });

        CentralPanel::default()
            .frame(Frame::new().inner_margin(self.theme.spacing.large).fill(Color32::from_gray(26)))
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
        self.exited.store(true, Ordering::SeqCst);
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

    fn exit_app(&mut self, ctx: &Context) {
        self.has_tray.store(false, Ordering::SeqCst);
        ctx.send_viewport_cmd(ViewportCommand::Close);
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
            keyboard_brightness: self.keyboard_brightness,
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
        self.keyboard_brightness = shared.keyboard_brightness;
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

                let clicked = self.saved_items.show(
                    ctx,
                    ui,
                    &mut self.current_profile,
                    &mut self.loaded_effect,
                    &self.theme.spacing,
                    &mut self.state_changed,
                    &self.zone_animations,
                    self.active_animation.as_deref(),
                );
                if let Some(animation) = clicked {
                    let name = animation.name.clone();
                    self.play_animation(animation);
                    // Keep Super + Space continuing from this animation if it sits in a slot.
                    self.hotkey_cycle_index = self.hotkey_slots.iter().position(|slot| matches!(slot, SlotTarget::Animation(n) if *n == name));
                    self.push(true);
                }
            });

            ui.vertical_centered_justified(|ui| {
                if self.loaded_effect.is_playing() && ui.button("Stop custom effect").clicked() {
                    self.loaded_effect.state = State::None;
                    self.state_changed = true;
                }

                Frame {
                    corner_radius: CornerRadius::same(6),
                    fill: Color32::from_gray(20),
                    ..Frame::default()
                }
                .show(ui, |ui| {
                    ui.style_mut().spacing.item_spacing = self.theme.spacing.default;
                    ScrollArea::vertical().show(ui, |ui| {
                        ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                            for val in Effects::iter() {
                                let text: &'static str = val.into();
                                let selected = self.current_profile.effect == val;
                                if ui.selectable_label(selected, text).clicked() {
                                    if !selected {
                                        self.current_profile.effect = match val {
                                            Effects::AudioVisualizer { .. } => Effects::AudioVisualizer {
                                                sensitivity: 30.0,
                                                random_colors: true,
                                            },
                                            Effects::Pomodoro { .. } => Effects::Pomodoro { duration_mins: 25 },
                                            Effects::FrequencyVisualizer { .. } => Effects::FrequencyVisualizer { sensitivity: 30.0 },
                                            other => other,
                                        };
                                        if matches!(val, Effects::Meteor) {
                                            self.current_profile.speed = 2;
                                        }
                                    }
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
        ui.horizontal(|ui| {
            ui.label("Keyboard brightness:");
            let mut level = self.keyboard_brightness;
            for option in [KeyboardBrightness::Dim, KeyboardBrightness::Medium, KeyboardBrightness::Full] {
                ui.selectable_value(&mut level, option, option.label());
            }
            #[cfg(target_os = "linux")]
            ui.label(RichText::new(format!("({} steps through these)", crate::shortcut_listener::BRIGHTNESS_LABEL)).weak());
            if level != self.keyboard_brightness {
                self.keyboard_brightness = level;
                level.apply();
                if !self.lighting_off {
                    if let Some(manager) = self.manager.as_ref() {
                        hotkey_service::restore(&self.shared.lock().unwrap(), &manager.handle());
                    }
                }
                self.push(true);
            }
        });
        ui.add_space(4.0);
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
        ui.small("Fn + Space itself is handled by the keyboard firmware and is not visible to the OS, so it cannot trigger this cycle.");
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
        if ctx.input(|i| i.viewport().close_requested()) && !*DENY_HIDING && self.has_tray.load(Ordering::Relaxed) {
            self.save_settings();

            self.visible.store(false, Ordering::SeqCst);
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            #[cfg(not(target_os = "windows"))]
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            #[cfg(target_os = "windows")]
            win_window::set_visible(self.win_hwnd, false);
        }
    }
}
