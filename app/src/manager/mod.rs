use crate::enums::{Direction, Effects, Message};

use crossbeam_channel::{Receiver, Sender};
use effects::{ambient, audio, custom, frequency_audio, pomodoro, ripple, swipe, wpm};
use error_stack::{Result, ResultExt};
use legion_rgb_driver::{BaseEffects, Keyboard, SPEED_RANGE};
use profile::Profile;
use single_instance::SingleInstance;
use std::{
    sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering},
    thread,
    time::Duration,
};
use std::{sync::Arc, thread::JoinHandle};
use thiserror::Error;

use self::{
    custom_effect::{CustomEffect, EffectType},
    zone_animation::ZoneAnimation,
};

pub mod custom_effect;
mod effects;
pub mod profile;
pub mod zone_animation;

pub use effects::show_effect_ui;

#[derive(Debug, Error, PartialEq)]
#[error("Could not create keyboard manager")]
pub enum ManagerCreationError {
    #[error("There was an error getting a valid keyboard")]
    AcquireKeyboard,
    #[error("An instance of the program is already running")]
    InstanceAlreadyRunning,
}

/// Lock-free live lighting and reactive telemetry shared with the GUI preview.
pub struct LiveTelemetry {
    pub zones: Arc<[AtomicU32; 4]>,
    pub audio_bands: [AtomicU16; 4],
    pub wpm_tenths: AtomicU16,
}

impl Default for LiveTelemetry {
    fn default() -> Self {
        Self {
            zones: Arc::new([AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)]),
            audio_bands: [AtomicU16::new(0), AtomicU16::new(0), AtomicU16::new(0), AtomicU16::new(0)],
            wpm_tenths: AtomicU16::new(0),
        }
    }
}

impl LiveTelemetry {
    pub fn read_zones(&self) -> [u8; 12] {
        let mut out = [0u8; 12];
        for (i, slot) in self.zones.iter().enumerate() {
            let packed = slot.load(Ordering::Relaxed);
            out[i * 3] = ((packed >> 16) & 0xFF) as u8;
            out[i * 3 + 1] = ((packed >> 8) & 0xFF) as u8;
            out[i * 3 + 2] = (packed & 0xFF) as u8;
        }
        out
    }

    pub fn read_audio_bands(&self) -> [f32; 4] {
        std::array::from_fn(|i| f32::from(self.audio_bands[i].load(Ordering::Relaxed)) / 1000.0)
    }

    pub fn read_wpm(&self) -> f32 {
        f32::from(self.wpm_tenths.load(Ordering::Relaxed)) / 10.0
    }

    pub fn clear_reactive(&self) {
        for band in &self.audio_bands {
            band.store(0, Ordering::Relaxed);
        }
        self.wpm_tenths.store(0, Ordering::Relaxed);
    }
}

/// Manager wrapper
pub struct EffectManager {
    pub tx: Sender<Message>,
    inner_handle: Option<JoinHandle<()>>,
    stop_signals: StopSignals,
    telemetry: Arc<LiveTelemetry>,
}

#[derive(Clone)]
pub struct ManagerHandle {
    tx: Sender<Message>,
    stop_signals: StopSignals,
}

impl ManagerHandle {
    pub fn shutdown(&self) {
        self.stop_signals.store_true();
        let _ = self.tx.send(Message::Exit);
    }
}

/// Controls the keyboard lighting logic
struct Inner {
    keyboard: Keyboard,
    rx: Receiver<Message>,
    stop_signals: StopSignals,
    telemetry: Arc<LiveTelemetry>,
    last_profile: Profile,
    operation_mode: OperationMode,
    // Can't drop this else it stops "reserving" whatever underlying implementation identifier it uses
    #[allow(dead_code)]
    single_instance: SingleInstance,
}

#[derive(Clone, Copy)]
pub enum OperationMode {
    Cli,
    Gui,
}

impl EffectManager {
    pub fn new(operation_mode: OperationMode) -> Result<Self, ManagerCreationError> {
        let stop_signals = StopSignals {
            manager_stop_signal: Arc::new(AtomicBool::new(false)),
            keyboard_stop_signal: Arc::new(AtomicBool::new(false)),
        };

        // Use the crate's name as the identifier, should be unique enough
        let single_instance = SingleInstance::new(env!("CARGO_PKG_NAME")).unwrap();

        if !single_instance.is_single() {
            return Err(ManagerCreationError::InstanceAlreadyRunning.into());
        }

        let telemetry = Arc::new(LiveTelemetry::default());
        let mut keyboard = legion_rgb_driver::get_keyboard(stop_signals.keyboard_stop_signal.clone())
            .change_context(ManagerCreationError::AcquireKeyboard)
            .attach_printable("Ensure that you have a supported model and that the application has access to it.")
            .attach_printable("On Linux, you may need to configure additional permissions")
            .attach_printable("https://github.com/KnightroParth/legion-keyboard-custom/blob/main/docs/Fedora-Guide.md#keyboard-permissions-udev-rules")?;
        keyboard.set_color_observer(telemetry.zones.clone());

        let (tx, rx) = crossbeam_channel::unbounded::<Message>();

        let mut inner = Inner {
            keyboard,
            rx,
            stop_signals: stop_signals.clone(),
            telemetry: telemetry.clone(),
            last_profile: Profile::default(),
            operation_mode,
            single_instance,
        };

        macro_rules! effect_thread_loop {
            ($e: expr) => {
                thread::spawn(move || loop {
                    match $e {
                        Some(message) => match message {
                            Message::Profile { profile } => {
                                inner.set_profile(profile);
                            }
                            Message::CustomEffect { effect } => {
                                inner.custom_effect(&effect);
                            }
                            Message::ZoneAnimation { animation } => inner.play_zone_animation(&animation),
                            Message::Off => inner.turn_off(),
                            Message::Exit => {
                                inner.on_exit();
                                break;
                            }
                        },
                        None => {
                            thread::sleep(Duration::from_millis(20));
                        }
                    }
                })
            };
        }

        let inner_handle = match operation_mode {
            OperationMode::Cli => effect_thread_loop!(inner.rx.try_recv().ok()),
            OperationMode::Gui => thread::spawn(move || {
                while let Ok(first) = inner.rx.recv() {
                    let mut latest = first;
                    for msg in inner.rx.try_iter() {
                        if matches!(latest, Message::Exit) {
                            break;
                        }
                        latest = msg;
                    }
                    match latest {
                        Message::Profile { profile } => inner.set_profile(profile),
                        Message::CustomEffect { effect } => inner.custom_effect(&effect),
                        Message::ZoneAnimation { animation } => inner.play_zone_animation(&animation),
                        Message::Off => inner.turn_off(),
                        Message::Exit => {
                            inner.on_exit();
                            break;
                        }
                    }
                }
            }),
        };

        let manager = Self {
            tx,
            inner_handle: Some(inner_handle),
            stop_signals,
            telemetry,
        };

        Ok(manager)
    }

    pub fn telemetry(&self) -> Arc<LiveTelemetry> {
        self.telemetry.clone()
    }

    pub fn handle(&self) -> ManagerHandle {
        ManagerHandle {
            tx: self.tx.clone(),
            stop_signals: self.stop_signals.clone(),
        }
    }

    pub fn set_profile(&mut self, profile: Profile) {
        self.stop_signals.store_true();
        let _ = self.tx.try_send(Message::Profile { profile });
    }

    pub fn custom_effect(&self, effect: CustomEffect) {
        self.stop_signals.store_true();
        let _ = self.tx.send(Message::CustomEffect { effect });
    }

    /// Stop the current effect and play a four-zone frame animation.
    pub fn zone_animation(&self, animation: ZoneAnimation) {
        self.stop_signals.store_true();
        let _ = self.tx.send(Message::ZoneAnimation { animation });
    }

    /// Stop the current effect and turn off all four RGB zones.
    pub fn turn_off(&mut self) {
        self.stop_signals.store_true();
        let _ = self.tx.send(Message::Off);
    }

    pub fn shutdown(mut self) {
        self.stop_signals.store_true();
        let _ = self.tx.send(Message::Exit);
        if let Some(handle) = self.inner_handle.take() {
            let _ = handle.join();
        };
    }
}

impl ManagerHandle {
    pub fn set_profile(&self, profile: Profile) {
        self.stop_signals.store_true();
        let _ = self.tx.send(Message::Profile { profile });
    }

    pub fn zone_animation(&self, animation: ZoneAnimation) {
        self.stop_signals.store_true();
        let _ = self.tx.send(Message::ZoneAnimation { animation });
    }

    pub fn turn_off(&self) {
        self.stop_signals.store_true();
        let _ = self.tx.send(Message::Off);
    }
}

impl Inner {
    fn reconnect_if_needed(&mut self) -> bool {
        if self.keyboard.refresh().is_ok() {
            return true;
        }
        if let Ok(mut kb) = legion_rgb_driver::get_keyboard(self.stop_signals.keyboard_stop_signal.clone()) {
            kb.set_color_observer(self.telemetry.zones.clone());
            self.keyboard = kb;
            return true;
        }
        false
    }

    fn turn_off(&mut self) {
        self.telemetry.clear_reactive();
        if !self.reconnect_if_needed() {
            eprintln!("Keyboard HID communication error: device unavailable.");
            return;
        }
        if let Err(err) = self
            .keyboard
            .set_effect(BaseEffects::Static)
            .and_then(|_| self.keyboard.set_brightness(1))
            .and_then(|_| self.keyboard.set_colors_to(&[0; 12]))
        {
            eprintln!("Turn off HID error: {err}");
        }
        self.stop_signals.store_false();
    }

    fn play_zone_animation(&mut self, animation: &ZoneAnimation) {
        self.telemetry.clear_reactive();
        self.stop_signals.store_false();
        if !self.reconnect_if_needed() {
            eprintln!("Keyboard HID communication error: device unavailable.");
            return;
        }
        if let Err(err) = self
            .keyboard
            .set_effect(BaseEffects::Static)
            .and_then(|_| self.keyboard.set_brightness(animation.brightness as u8 + 1))
        {
            eprintln!("Zone animation init HID error: {err}");
            return;
        }

        let start = std::time::Instant::now();
        let mut last_sent: Option<[u8; 12]> = None;
        loop {
            if self.stop_signals.manager_stop_signal.load(Ordering::SeqCst) {
                return;
            }
            let (colors, wait) = animation.sample(start.elapsed().as_millis() as u64);
            if last_sent != Some(colors) {
                if let Err(err) = self.keyboard.set_colors_to(&colors) {
                    eprintln!("Zone animation HID error: {err}");
                    return;
                }
                last_sent = Some(colors);
            }
            let Some(wait) = wait else {
                // Final frame reached: the hardware holds it, nothing left to do.
                return;
            };
            // Sleep until the next change, waking periodically to honour stop requests.
            let mut remaining = wait.max(1);
            while remaining > 0 {
                if self.stop_signals.manager_stop_signal.load(Ordering::SeqCst) {
                    return;
                }
                let slice = remaining.min(50);
                thread::sleep(Duration::from_millis(slice));
                remaining -= slice;
            }
        }
    }

    fn set_profile(&mut self, mut profile: Profile) {
        self.telemetry.clear_reactive();
        self.last_profile = profile.clone();
        self.stop_signals.store_false();

        if !self.reconnect_if_needed() {
            eprintln!("Keyboard HID communication error: device unavailable.");
            return;
        }

        let setup_res = if profile.effect.is_built_in() && !(matches!(profile.effect, Effects::Wave) && matches!(self.operation_mode, OperationMode::Gui)) {
            let clamped_speed = self.clamp_speed(profile.speed);
            self.keyboard.set_speed(clamped_speed)
        } else {
            // Software effects (including GUI Wave) rapidly update static colors
            self.keyboard.set_effect(BaseEffects::Static)
        };
        if let Err(err) = setup_res {
            eprintln!("Failed to initialize effect: {err}");
            return;
        }

        if let Err(err) = self.keyboard.set_brightness(profile.brightness as u8 + 1) {
            eprintln!("Failed to set brightness: {err}");
            return;
        }

        self.apply_effect(&mut profile);
        self.stop_signals.store_false();
    }

    fn on_exit(&mut self) {
        // If GUI was running smooth software Wave, hand off to hardware Wave so lighting persists on exit.
        if matches!(self.operation_mode, OperationMode::Gui) && self.last_profile.effect == Effects::Wave {
            let clamped_speed = self.clamp_speed(self.last_profile.speed);
            let _ = self.keyboard.set_speed(clamped_speed);
            let _ = self.keyboard.set_brightness(self.last_profile.brightness as u8 + 1);
            let hw_wave = match self.last_profile.direction {
                Direction::Left => BaseEffects::LeftWave,
                Direction::Right => BaseEffects::RightWave,
            };
            let _ = self.keyboard.set_effect(hw_wave);
        }
    }

    fn clamp_speed(&self, speed: u8) -> u8 {
        speed.clamp(SPEED_RANGE.min().unwrap(), SPEED_RANGE.max().unwrap())
    }

    fn apply_effect(&mut self, profile: &mut Profile) {
        match profile.effect {
            Effects::Static => {
                if let Err(err) = self.keyboard.set_colors_to(&profile.rgb_array()).and_then(|_| self.keyboard.set_effect(BaseEffects::Static)) {
                    eprintln!("Static HID error: {err}");
                }
            }
            Effects::Breath => {
                if let Err(err) = self.keyboard.set_colors_to(&profile.rgb_array()).and_then(|_| self.keyboard.set_effect(BaseEffects::Breath)) {
                    eprintln!("Breath HID error: {err}");
                }
            }
            Effects::Smooth => {
                if let Err(err) = self.keyboard.set_effect(BaseEffects::Smooth) {
                    eprintln!("Smooth HID error: {err}");
                }
            }
            Effects::Wave => match self.operation_mode {
                OperationMode::Gui => custom::play_wave(self, profile),
                OperationMode::Cli => {
                    let effect = match profile.direction {
                        Direction::Left => BaseEffects::LeftWave,
                        Direction::Right => BaseEffects::RightWave,
                    };
                    if let Err(err) = self.keyboard.set_effect(effect) {
                        eprintln!("Wave HID error: {err}");
                    }
                }
            },
            Effects::AmbientLight => ambient::play(self),
            Effects::SmoothWave { mode, clean_with_black } => {
                profile.rgb_zones = profile::arr_to_zones([255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 0, 255]);
                swipe::play(self, profile, mode, clean_with_black);
            }
            Effects::Swipe { mode, clean_with_black } => swipe::play(self, profile, mode, clean_with_black),
            Effects::Ripple => ripple::play(self, profile),
            Effects::AudioVisualizer { sensitivity, random_colors } => audio::play(self, profile, sensitivity, random_colors),
            Effects::WpmHeatMap => wpm::play(self, profile),
            Effects::OceanWave => custom::play_ocean(self, profile),
            Effects::Meteor => custom::play_meteor(self, profile),
            Effects::Pomodoro { duration_mins } => pomodoro::play(self, profile, duration_mins),
            Effects::FrequencyVisualizer { sensitivity } => frequency_audio::play(self, profile, sensitivity),
        }
    }

    fn custom_effect(&mut self, custom_effect: &CustomEffect) {
        self.telemetry.clear_reactive();
        self.stop_signals.store_false();
        if !self.reconnect_if_needed() {
            eprintln!("Keyboard HID communication error: device unavailable.");
            return;
        }
        let _ = self.keyboard.set_effect(BaseEffects::Static);

        loop {
            for step in &custom_effect.effect_steps {
                if let Err(err) = self.keyboard.set_brightness(step.brightness) {
                    eprintln!("Custom effect brightness error: {err}");
                    return;
                }
                let res = match step.step_type {
                    EffectType::Set => self.keyboard.set_colors_to(&step.rgb_array),
                    _ => self.keyboard.transition_colors_to(&step.rgb_array, step.steps, step.delay_between_steps),
                };
                if let Err(err) = res {
                    eprintln!("Custom effect HID error: {err}");
                    return;
                }
                if self.stop_signals.manager_stop_signal.load(Ordering::SeqCst) {
                    return;
                }
                thread::sleep(Duration::from_millis(step.sleep));
            }
            if !custom_effect.should_loop {
                break;
            }
        }
    }
}

impl Drop for EffectManager {
    fn drop(&mut self) {
        let _ = self.tx.send(Message::Exit);
    }
}

#[derive(Clone)]
pub struct StopSignals {
    pub manager_stop_signal: Arc<AtomicBool>,
    pub keyboard_stop_signal: Arc<AtomicBool>,
}

impl StopSignals {
    pub fn store_true(&self) {
        self.keyboard_stop_signal.store(true, Ordering::SeqCst);
        self.manager_stop_signal.store(true, Ordering::SeqCst);
    }
    pub fn store_false(&self) {
        self.keyboard_stop_signal.store(false, Ordering::SeqCst);
        self.manager_stop_signal.store(false, Ordering::SeqCst);
    }
}
