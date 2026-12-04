use std::{process, thread, time::Duration};

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use device_query::{DeviceQuery, Keycode};
#[cfg(debug_assertions)]
use eframe::egui::style::DebugOptions;
use eframe::{
    egui::{CentralPanel, Context, CornerRadius, Frame, Layout, ScrollArea, Style, TopBottomPanel, ViewportCommand},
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
    manager::{self, custom_effect::CustomEffect, profile::Profile, show_effect_ui, EffectManager, ManagerCreationError},
    persist::Settings,
    tray::{QUIT_ID, SHOW_ID},
    DENY_HIDING,
};

use self::{menu_bar::MenuBarState, saved_items::SavedItems, style::Theme};

mod menu_bar;
mod modals;
mod saved_items;
pub mod style;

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

    menu_bar: MenuBarState,
    saved_items: SavedItems,
    global_rgb: [u8; 3],
    theme: Theme,
    toasts: Toasts,
}

pub enum GuiMessage {
    CycleProfiles,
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
        let Settings { current_profile, profiles, effects } = settings;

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
            // Default to true for an instant update on launch
            state_changed: true,
            loaded_effect: LoadedEffect::default(),
            current_profile,

            menu_bar: MenuBarState::new(gui_tx_c),
            saved_items: SavedItems::new(profiles, effects),
            global_rgb: [0; 3],
            theme: Theme::default(),
            toasts: Toasts::default(),
        };

        // Update the state according to the option chosen by the user
        match output {
            OutputType::Profile(profile) => app.current_profile = profile,
            OutputType::Custom(effect) => app.loaded_effect = LoadedEffect::queued(effect),
            OutputType::NoArgs => {}
            OutputType::Exit => unreachable!("Exiting the app supersedes starting the GUI"),
        }

        // Start lighting immediately even when launched hidden (-w)
        app.update_state();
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
        if self.manager.is_some() {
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
        if let Ok(message) = self.gui_rx.try_recv() {
            match message {
                GuiMessage::CycleProfiles => self.cycle_profiles(),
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
                ui.style_mut().spacing.item_spacing = Vec2::splat(self.theme.spacing.large);
                self.show_ui_elements(ctx, ui);
            });

        if self.state_changed {
            self.update_state();
        }

        self.handle_close_request(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.exited.store(true, Ordering::SeqCst);
        let SavedItems { profiles, custom_effects, .. } = self.saved_items.clone();

        let mut settings = Settings::new(profiles, custom_effects, self.current_profile.clone());

        settings.save();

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

    fn cycle_profiles(&mut self) {
        let len = self.saved_items.profiles.len();

        let current_profile_name = &self.current_profile.name;

        if let Some((i, _)) = self.saved_items.profiles.iter().enumerate().find(|(_, profile)| &profile.name == current_profile_name) {
            if i == len - 1 && len > 0 {
                self.current_profile = self.saved_items.profiles[0].clone();
            } else {
                self.current_profile = self.saved_items.profiles[i + 1].clone();
            }

            self.state_changed = true;
        }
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

                self.saved_items
                    .show(ctx, ui, &mut self.current_profile, &mut self.loaded_effect, &self.theme.spacing, &mut self.state_changed);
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

    fn show_effect_ui(&mut self, ui: &mut eframe::egui::Ui) {
        ui.add_enabled_ui(self.loaded_effect.is_none(), |ui| {
            show_effect_ui(ui, &mut self.current_profile, &mut self.state_changed, &self.theme);
        });
    }

    fn update_state(&mut self) {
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
            let SavedItems { profiles, custom_effects, .. } = self.saved_items.clone();
            Settings::new(profiles, custom_effects, self.current_profile.clone()).save();

            self.visible.store(false, Ordering::SeqCst);
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            #[cfg(not(target_os = "windows"))]
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            #[cfg(target_os = "windows")]
            win_window::set_visible(self.win_hwnd, false);
        }
    }
}
