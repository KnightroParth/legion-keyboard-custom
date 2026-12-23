use std::{process, thread, time::Duration};

#[cfg(all(not(target_os = "linux"), not(target_os = "windows")))]
use device_query::{DeviceQuery, Keycode};

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
#[cfg(debug_assertions)]
use eframe::egui::style::DebugOptions;
use eframe::{
    egui::{CentralPanel, ComboBox, Context, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText, ScrollArea, SidePanel, Slider, Stroke, Style, TopBottomPanel, Ui, ViewportCommand},
    emath::Align,
    epaint::{Color32, Vec2},
    CreationContext,
};

use egui_notify::Toasts;
use legion_rgb_driver::SPEED_RANGE;
use tray_icon::{menu::MenuEvent, MouseButton, MouseButtonState, TrayIconEvent};

use crate::{
    cli::OutputType,
    enums::{Brightness, Effects, SwipeMode},
    hotkey_service::{self, KeyboardBrightness, SharedSettings},
    hotkey_slots::{SlotTarget, SLOT_COUNT},
    manager::{
        self,
        custom_effect::CustomEffect,
        profile::Profile,
        show_effect_ui,
        zone_animation::ZoneAnimation,
        EffectManager, LiveTelemetry, ManagerCreationError,
    },
    persist::Settings,
    tray::{QUIT_ID, SHOW_ID},
    DENY_HIDING,
};

use self::{
    menu_bar::MenuBarState,
    presets::PresetCatalog,
    saved_items::SavedItems,
    slot_manager::{SlotAction, SlotManager},
    style::{Theme, ACCENT_LEGION, ACCENT_SOFT, BG_CANVAS, BG_EXTREME, BG_SURFACE, BG_SURFACE_ALT, BORDER_SUBTLE, TEXT_MUTED, TEXT_PRIMARY, WARNING_AMBER},
    zone_studio::{StudioAction, ZoneStudio},
};

mod keyboard_preview;
mod easter_egg;
mod menu_bar;
mod modals;
mod presets;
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
        fn GetAsyncKeyState(v_key: i32) -> i16;
    }

    const WM_CLOSE: u32 = 0x0010;
    const VK_LWIN: i32 = 0x5B;
    const VK_RMENU: i32 = 0xA5;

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

    pub fn is_cycle_shortcut_pressed() -> bool {
        unsafe { (GetAsyncKeyState(VK_LWIN) as u16 & 0x8000) != 0 && (GetAsyncKeyState(VK_RMENU) as u16 & 0x8000) != 0 }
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
    telemetry: Option<Arc<LiveTelemetry>>,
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
    selected_zone: Option<usize>,
    presets: PresetCatalog,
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
        let telemetry = manager.as_ref().map(EffectManager::telemetry);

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
            telemetry,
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
            selected_zone: Some(0),
            presets: PresetCatalog::load(),
            slot_manager: SlotManager::default(),
            studio: ZoneStudio::default(),

            menu_bar: MenuBarState::new(gui_tx_c),
            saved_items: SavedItems::new(profiles, effects),
            global_rgb: [0, 168, 232],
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

    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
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

            #[cfg(target_os = "windows")]
            thread::spawn(move || {
                let mut lock_switching = false;
                loop {
                    if win_window::is_cycle_shortcut_pressed() {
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

            #[cfg(all(not(target_os = "linux"), not(target_os = "windows")))]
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

        TopBottomPanel::top("top-panel")
            .frame(
                Frame::new()
                    .fill(BG_EXTREME)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                self.menu_bar
                    .show(ctx, ui, &mut self.current_profile, &mut self.loaded_effect, &mut self.state_changed, &mut self.toasts);
                ui.add_space(4.0);
                self.show_top_tabs(ui);
            });

        TopBottomPanel::bottom("bottom-dock")
            .frame(
                Frame::new()
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(Margin::symmetric(14, 8)),
            )
            .show(ctx, |ui| {
                self.show_bottom_dock(ctx, ui);
            });

        if self.tab == MainTab::Controls {
            SidePanel::left("effects-sidebar")
                .resizable(false)
                .exact_width(196.0)
                .frame(
                    Frame::new()
                        .fill(Color32::from_rgb(20, 22, 27))
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .inner_margin(Margin::symmetric(10, 12)),
                )
                .show(ctx, |ui| {
                    self.show_effects_sidebar(ui);
                });
        }

        CentralPanel::default()
            .frame(Frame::new().inner_margin(Margin::same(14)).fill(BG_CANVAS))
            .show(ctx, |ui| match self.tab {
                MainTab::Controls => {
                    self.show_editing_banner(ui);
                    self.show_controls_workspace(ctx, ui);
                }
                MainTab::Slots => self.show_slots_tab(ui),
                MainTab::Studio => self.show_studio_tab(ui),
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

        // Only animate at 30 FPS when the window is visible, not minimized, and an active effect/preset/animation needs live updates.
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let needs_live_repaint = !self.lighting_off
            && (!matches!(self.current_profile.effect, Effects::Static) || self.loaded_effect.is_playing() || self.active_animation.is_some());
        if self.visible.load(Ordering::Relaxed) && !minimized && self.tab == MainTab::Controls && needs_live_repaint {
            ctx.request_repaint_after(Duration::from_millis(33));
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

        ctx.set_style(style);
    }

    fn exit_app(&mut self, ctx: &Context) {
        self.has_tray.store(false, Ordering::SeqCst);
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    #[cfg_attr(target_os = "windows", allow(unused_variables))]
    fn hide_to_tray(&mut self, ctx: &Context) {
        if *DENY_HIDING || !self.has_tray.load(Ordering::Relaxed) {
            return;
        }
        self.save_settings();
        self.visible.store(false, Ordering::SeqCst);
        #[cfg(not(target_os = "windows"))]
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        #[cfg(target_os = "windows")]
        win_window::set_visible(self.win_hwnd, false);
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

    fn show_top_tabs(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            for (tab, label) in [(MainTab::Controls, "Effects & Presets"), (MainTab::Slots, "Shortcut Slots"), (MainTab::Studio, "Zone Animation Studio")] {
                let selected = self.tab == tab;
                let text = RichText::new(label).strong().color(if selected { Color32::WHITE } else { TEXT_MUTED });
                let btn = eframe::egui::Button::new(text)
                    .fill(if selected { ACCENT_SOFT } else { Color32::TRANSPARENT })
                    .stroke(if selected { Stroke::new(1.0_f32, ACCENT_LEGION) } else { Stroke::NONE })
                    .corner_radius(CornerRadius::same(6));
                if ui.add(btn).clicked() {
                    self.tab = tab;
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let power_label = if self.lighting_off { "Resume RGB" } else { "RGB Off" };
                let power_fill = if self.lighting_off { Color32::from_rgb(75, 42, 42) } else { BG_SURFACE_ALT };
                if ui
                    .add(
                        eframe::egui::Button::new(RichText::new(power_label).small().strong())
                            .fill(power_fill)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    if self.lighting_off {
                        if let Some(anim) = self.active_animation.clone().and_then(|n| self.zone_animations.iter().find(|a| a.name == n).cloned()) {
                            self.play_animation(anim);
                            self.push(true);
                        } else {
                            if self.loaded_effect.is_playing() {
                                self.loaded_effect.state = State::Queued;
                            }
                            self.state_changed = true;
                        }
                    } else {
                        self.lighting_off = true;
                        if let Some(m) = self.manager.as_mut() {
                            m.turn_off();
                        }
                        self.push(true);
                    }
                }

                let status = self.active_mode_label();
                Frame::new()
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(RichText::new(status).small().color(ACCENT_LEGION));
                    });
            });
        });
    }

    fn show_effects_sidebar(&mut self, ui: &mut Ui) {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);

            self.sidebar_group(ui, "STATIC & AMBIENT", &[Effects::Static, Effects::AmbientLight, Effects::Pomodoro { duration_mins: 25 }]);

            ui.add_space(8.0);
            self.sidebar_group(
                ui,
                "DYNAMIC WAVES",
                &[
                    Effects::Wave,
                    Effects::Smooth,
                    Effects::Breath,
                    Effects::SmoothWave {
                        mode: SwipeMode::Change,
                        clean_with_black: false,
                    },
                    Effects::Swipe {
                        mode: SwipeMode::Change,
                        clean_with_black: false,
                    },
                    Effects::OceanWave,
                    Effects::Meteor,
                ],
            );

            ui.add_space(8.0);
            self.sidebar_group(
                ui,
                "REACTIVE",
                &[
                    Effects::Ripple,
                    Effects::AudioVisualizer {
                        sensitivity: 30.0,
                        random_colors: true,
                    },
                    Effects::FrequencyVisualizer { sensitivity: 30.0 },
                    Effects::WpmHeatMap,
                ],
            );

            if !self.presets.presets.is_empty() {
                ui.add_space(8.0);
                ui.label(RichText::new("CUSTOM PRESETS").small().strong().color(TEXT_MUTED));
                ui.add_space(2.0);
                for idx in 0..self.presets.presets.len() {
                    let clicked = {
                        let preset = &self.presets.presets[idx];
                        let name = preset.name.as_deref().unwrap_or("Preset");
                        let selected = !self.lighting_off && self.loaded_effect.is_playing() && &self.loaded_effect.effect == preset;
                        self.sidebar_button(ui, name, selected).clicked()
                    };
                    if clicked {
                        self.loaded_effect = LoadedEffect::queued(self.presets.presets[idx].clone());
                        self.state_changed = true;
                    }
                }
            }
        });
    }

    fn sidebar_group(&mut self, ui: &mut Ui, title: &str, items: &[Effects]) {
        ui.label(RichText::new(title).small().strong().color(TEXT_MUTED));
        ui.add_space(2.0);
        for &val in items {
            let text: &'static str = val.into();
            let selected = !self.lighting_off && self.loaded_effect.is_none() && self.active_animation.is_none() && self.current_profile.effect == val;
            if self.sidebar_button(ui, text, selected).clicked() {
                if self.current_profile.effect != val {
                    self.current_profile.effect = val;
                    if matches!(val, Effects::Meteor) {
                        self.current_profile.speed = 2;
                    } else if val.is_built_in() {
                        self.current_profile.speed = self.current_profile.speed.clamp(*SPEED_RANGE.start(), *SPEED_RANGE.end());
                    }
                }
                self.loaded_effect.state = State::None;
                self.state_changed = true;
            }
        }
    }

    fn sidebar_button(&self, ui: &mut Ui, label: &str, selected: bool) -> eframe::egui::Response {
        let width = ui.available_width();
        let fill = if selected { ACCENT_SOFT } else { Color32::TRANSPARENT };
        let stroke = if selected { Stroke::new(1.0_f32, ACCENT_LEGION) } else { Stroke::NONE };
        let text = RichText::new(label).color(if selected { Color32::WHITE } else { TEXT_PRIMARY });
        let btn = eframe::egui::Button::new(text).min_size(Vec2::new(width, 26.0)).fill(fill).stroke(stroke).corner_radius(CornerRadius::same(6));
        ui.with_layout(Layout::top_down_justified(Align::Min), |ui| ui.add(btn)).inner
    }

    fn show_controls_workspace(&mut self, ctx: &Context, ui: &mut Ui) {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);

            // ── 1. Interactive 4-Zone Keyboard Hero ─────────────────────────
            self.theme.card_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("4-ZONE KEYBOARD PREVIEW").small().strong().color(TEXT_MUTED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.loaded_effect.is_playing() && ui.small_button("Stop Preset").clicked() {
                            self.loaded_effect.state = State::None;
                            self.state_changed = true;
                        } else if self.active_animation.is_some() && ui.small_button("Stop Animation").clicked() {
                            self.active_animation = None;
                            self.state_changed = true;
                        }
                        self.show_live_mini_visualizer(ui);
                    });
                });
                ui.add_space(6.0);

                let can_tweak_colors = !self.lighting_off && self.current_profile.effect.takes_color_array() && self.loaded_effect.is_none() && self.active_animation.is_none();
                let colors = self.hero_colors(ui.input(|i| i.time));
                let highlight = if can_tweak_colors { self.selected_zone } else { None };
                if let Some(zone) = keyboard_preview::show(ui, &colors, highlight, can_tweak_colors) {
                    self.selected_zone = Some(zone);
                }
            });

            // ── 2. Zone Color Controls ──────────────────────────────────────
            let can_tweak_colors = !self.lighting_off && self.current_profile.effect.takes_color_array() && self.loaded_effect.is_none() && self.active_animation.is_none();
            self.theme.card_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("ZONE COLORS").small().strong().color(TEXT_MUTED));
                    if !can_tweak_colors {
                        ui.label(RichText::new("(driven automatically by current mode)").small().color(TEXT_MUTED));
                    }
                });
                ui.add_space(4.0);
                ui.add_enabled_ui(can_tweak_colors, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                        for i in 0..4 {
                            let is_sel = can_tweak_colors && self.selected_zone == Some(i);
                            let border = if is_sel { Stroke::new(1.5_f32, ACCENT_LEGION) } else { Stroke::new(1.0_f32, BORDER_SUBTLE) };
                            let fill = if is_sel { ACCENT_SOFT } else { BG_SURFACE_ALT };
                            Frame::new()
                                .fill(fill)
                                .stroke(border)
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let label = format!("Z{}", i + 1);
                                        if ui.selectable_label(is_sel, label).clicked() {
                                            self.selected_zone = Some(i);
                                        }
                                        if ui.color_edit_button_srgb(&mut self.current_profile.rgb_zones[i].rgb).changed() {
                                            self.selected_zone = Some(i);
                                            self.state_changed = true;
                                        }
                                    });
                                });
                        }

                        Frame::new()
                            .fill(BG_SURFACE_ALT)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("All").small().color(TEXT_MUTED));
                                    if ui.color_edit_button_srgb(&mut self.global_rgb).changed() {
                                        for i in 0..4 {
                                            self.current_profile.rgb_zones[i].rgb = self.global_rgb;
                                        }
                                        self.state_changed = true;
                                    }
                                });
                            });
                    });
                });
            });

            // ── 3. Effect Parameters Card ───────────────────────────────────
            self.theme.card_frame().show(ui, |ui| {
                let effect_title: &'static str = self.current_profile.effect.into();
                ui.label(RichText::new(format!("PARAMETERS · {}", effect_title.to_uppercase())).small().strong().color(TEXT_MUTED));
                ui.add_space(4.0);
                self.show_effect_ui(ui);
            });

            // ── 4. Visual Custom-Effect Preset Cards ────────────────────────
            self.theme.card_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("VISUAL PRESETS").small().strong().color(TEXT_MUTED));
                    ui.label(RichText::new("(from custom-effects/)").small().color(TEXT_MUTED));
                });
                ui.add_space(6.0);
                let active_preset = (!self.lighting_off && self.loaded_effect.is_playing()).then_some(&self.loaded_effect.effect);
                if let Some(effect) = self.presets.show_cards(ui, active_preset) {
                    self.loaded_effect = LoadedEffect::queued(effect);
                    self.state_changed = true;
                }
            });

            // ── 5. Saved Profiles, Animations & User Custom Effects ─────────
            self.theme.card_frame().show(ui, |ui| {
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
        });
    }

    fn show_live_mini_visualizer(&self, ui: &mut Ui) {
        if self.lighting_off || !self.loaded_effect.is_none() || self.active_animation.is_some() {
            return;
        }

        match self.current_profile.effect {
            Effects::FrequencyVisualizer { .. } | Effects::AudioVisualizer { .. } => {
                let bands = self.telemetry.as_ref().map(|t| t.read_audio_bands()).unwrap_or([0.0; 4]);
                Frame::new()
                    .fill(BG_EXTREME)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("SPECTRUM").small().color(TEXT_MUTED));
                            let (rect, _) = ui.allocate_exact_size(Vec2::new(34.0, 14.0), eframe::egui::Sense::hover());
                            let painter = ui.painter_at(rect);
                            for (i, level) in bands.into_iter().enumerate() {
                                let bar_h = (level.clamp(0.08, 1.0) * rect.height()).max(2.0);
                                let x = rect.left() + i as f32 * 9.0;
                                let bar = Rect::from_min_max(Pos2::new(x, rect.bottom() - bar_h), Pos2::new(x + 6.0, rect.bottom()));
                                painter.rect_filled(bar, CornerRadius::same(2), ACCENT_LEGION);
                            }
                        });
                    });
            }
            Effects::WpmHeatMap => {
                let wpm = self.telemetry.as_ref().map(|t| t.read_wpm()).unwrap_or(0.0);
                let badge_col = if wpm < 25.0 {
                    ACCENT_LEGION
                } else if wpm < 55.0 {
                    WARNING_AMBER
                } else {
                    Color32::from_rgb(255, 90, 70)
                };
                Frame::new()
                    .fill(BG_EXTREME)
                    .stroke(Stroke::new(1.0_f32, badge_col))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(RichText::new(format!("{wpm:.0} WPM")).small().strong().color(badge_col));
                    });
            }
            Effects::Pomodoro { duration_mins } => {
                Frame::new()
                    .fill(BG_EXTREME)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(RichText::new(format!("⏱ {duration_mins}m")).small().color(TEXT_PRIMARY));
                    });
            }
            _ => {}
        }
    }

    fn show_bottom_dock(&mut self, ctx: &Context, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 0.0);

            // Profile quick-switcher
            let current_name = if self.lighting_off {
                "RGB Off".to_string()
            } else if let Some(ref anim) = self.active_animation {
                format!("🎞 {anim}")
            } else if self.loaded_effect.is_playing() {
                self.loaded_effect.effect.name.clone().unwrap_or_else(|| "Custom Preset".to_string())
            } else {
                self.current_profile.name.clone().unwrap_or_else(|| "Custom".to_string())
            };

            ui.label(RichText::new("Profile").small().color(TEXT_MUTED));
            ComboBox::from_id_salt("dock-profile")
                .width(120.0)
                .selected_text(current_name)
                .show_ui(ui, |ui| {
                    if self.saved_items.profiles.is_empty() {
                        ui.label("No saved profiles");
                    }
                    for prof in self.saved_items.profiles.clone() {
                        let name = prof.name.as_deref().unwrap_or("Unnamed");
                        let selected = self.active_animation.is_none() && self.loaded_effect.is_none() && self.current_profile == prof;
                        if ui.selectable_label(selected, name).clicked() {
                            self.current_profile = prof;
                            self.loaded_effect.state = State::None;
                            self.state_changed = true;
                        }
                    }
                });

            ui.separator();

            // Effect brightness (Low / High)
            let can_effect = !self.lighting_off && self.loaded_effect.is_none() && self.active_animation.is_none();
            ui.add_enabled_ui(can_effect, |ui| {
                ui.label(RichText::new("Brightness").small().color(TEXT_MUTED));
                for b in [Brightness::Low, Brightness::High] {
                    let text: &'static str = b.into();
                    if ui.selectable_value(&mut self.current_profile.brightness, b, text).changed() {
                        self.state_changed = true;
                    }
                }
            });

            // Keyboard-wide output level (Dim / Med / Bright)
            ui.separator();
            ui.label(RichText::new("Level").small().color(TEXT_MUTED));
            for level in [KeyboardBrightness::Dim, KeyboardBrightness::Medium, KeyboardBrightness::Full] {
                if ui.selectable_label(self.keyboard_brightness == level, level.label()).clicked() && self.keyboard_brightness != level {
                    self.keyboard_brightness = level;
                    level.apply();
                    self.push(true);
                    if !self.lighting_off {
                        if let Some(manager) = self.manager.as_ref() {
                            if self.loaded_effect.is_playing() {
                                manager.custom_effect(self.loaded_effect.effect.clone());
                            } else {
                                hotkey_service::restore(&self.shared.lock().unwrap(), &manager.handle());
                            }
                        }
                    }
                }
            }

            // Animation speed
            ui.separator();
            let can_speed = can_effect && self.current_profile.effect.takes_speed();
            let range = if self.current_profile.effect.is_built_in() { SPEED_RANGE } else { 1..=10 };
            ui.add_enabled_ui(can_speed, |ui| {
                ui.spacing_mut().slider_width = 72.0;
                ui.label(RichText::new("Speed").small().color(TEXT_MUTED));
                if ui.add(Slider::new(&mut self.current_profile.speed, range)).changed() {
                    self.state_changed = true;
                }
            });

            // Minimize to Tray action
            if !*DENY_HIDING && self.has_tray.load(Ordering::Relaxed) {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            eframe::egui::Button::new(RichText::new("Hide to Tray").small())
                                .fill(BG_SURFACE_ALT)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        self.hide_to_tray(ctx);
                    }
                });
            }
        });
    }

    fn active_mode_label(&self) -> String {
        if self.lighting_off {
            "RGB Off".to_string()
        } else if let Some(ref anim) = self.active_animation {
            format!("Animation: {anim}")
        } else if self.loaded_effect.is_playing() {
            format!("Preset: {}", self.loaded_effect.effect.name.as_deref().unwrap_or("Custom"))
        } else {
            let name: &'static str = self.current_profile.effect.into();
            format!("Active: {name}")
        }
    }

    fn hero_colors(&self, time_secs: f64) -> [u8; 12] {
        if self.lighting_off {
            return [0; 12];
        }
        if self.active_animation.is_some() || self.loaded_effect.is_playing() {
            return self.telemetry.as_ref().map(|t| t.read_zones()).unwrap_or([0; 12]);
        }
        match self.current_profile.effect {
            Effects::Static => self.current_profile.rgb_array(),
            Effects::Breath => {
                let speed = f64::from(self.current_profile.speed.max(1));
                let wave = ((time_secs * (0.8 + speed * 0.55)).sin() * 0.425 + 0.575) as f32;
                let mut arr = self.current_profile.rgb_array();
                for byte in &mut arr {
                    *byte = (*byte as f32 * wave).round().clamp(0.0, 255.0) as u8;
                }
                arr
            }
            Effects::Smooth => {
                let speed = f64::from(self.current_profile.speed.max(1));
                let hue = ((time_secs * (0.08 + speed * 0.05)).fract()) as f32;
                let rgb = hsv_to_rgb(hue, 1.0, 1.0);
                [rgb[0], rgb[1], rgb[2], rgb[0], rgb[1], rgb[2], rgb[0], rgb[1], rgb[2], rgb[0], rgb[1], rgb[2]]
            }
            _ => self
                .telemetry
                .as_ref()
                .map(|t| t.read_zones())
                .unwrap_or_else(|| self.current_profile.rgb_array()),
        }
    }

    fn show_editing_banner(&mut self, ui: &mut eframe::egui::Ui) {
        let Some(name) = self.editing_profile.clone() else { return };
        Frame::new()
            .fill(ACCENT_SOFT)
            .stroke(Stroke::new(1.0_f32, ACCENT_LEGION))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Editing saved profile '{name}'")).strong());
                    if ui.button("Save changes").clicked() {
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
            });
        ui.add_space(8.0);
    }

    fn show_slots_tab(&mut self, ui: &mut eframe::egui::Ui) {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            self.theme.card_frame().show(ui, |ui| {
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
                ui.label(RichText::new("Fn + Space itself is handled by the keyboard firmware and is not visible to the OS, so it cannot trigger this cycle.").small().color(TEXT_MUTED));
            });
        });
    }

    fn show_studio_tab(&mut self, ui: &mut eframe::egui::Ui) {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            self.theme.card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new("This keyboard has 4 RGB zones (hardware limit). Each frame sets one colour per zone; single keys or text cannot be lit.")
                        .small()
                        .color(TEXT_MUTED),
                );
                ui.add_space(4.0);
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
            });
        });
    }

    fn show_effect_ui(&mut self, ui: &mut eframe::egui::Ui) {
        ui.add_enabled_ui(!self.lighting_off && self.loaded_effect.is_none() && self.active_animation.is_none(), |ui| {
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
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide_to_tray(ctx);
        }
    }
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h6 = h * 6.0;
    let sector = h6.floor() as i32;
    let f = h6 - sector as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));

    let (r, g, b) = match sector.rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };

    [(r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8]
}
