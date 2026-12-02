use crate::enums::{Direction, Effects, Message};

use crossbeam_channel::{Receiver, Sender};
use effects::{ambient, audio, custom, frequency_audio, lightning, pomodoro, ripple, swipe, system_monitor, wpm};
use error_stack::{Result, ResultExt};
use legion_rgb_driver::{BaseEffects, Keyboard, SPEED_RANGE};
use profile::Profile;
use rand::{rng, rngs::ThreadRng};
use single_instance::SingleInstance;
use std::{
    sync::atomic::{AtomicBool, Ordering},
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

/// Manager wrapper
pub struct EffectManager {
    pub tx: Sender<Message>,
    inner_handle: Option<JoinHandle<()>>,
    stop_signals: StopSignals,
}

/// Controls the keyboard lighting logic
struct Inner {
    keyboard: Keyboard,
    rx: Receiver<Message>,
    stop_signals: StopSignals,
    last_profile: Profile,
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

        let keyboard = legion_rgb_driver::get_keyboard(stop_signals.keyboard_stop_signal.clone())
            .change_context(ManagerCreationError::AcquireKeyboard)
            .attach_printable("Ensure that you have a supported model and that the application has access to it.")
            .attach_printable("On Linux, you may need to configure additional permissions")
            .attach_printable("https://github.com/4JX/L5P-Keyboard-RGB#usage")?;

        let (tx, rx) = crossbeam_channel::unbounded::<Message>();

        let mut inner = Inner {
            keyboard,
            rx,
            stop_signals: stop_signals.clone(),
            last_profile: Profile::default(),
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
                            Message::Exit => break,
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
            OperationMode::Gui => effect_thread_loop!(inner.rx.try_iter().last()),
        };

        let manager = Self {
            tx,
            inner_handle: Some(inner_handle),
            stop_signals,
        };

        Ok(manager)
    }

    pub fn set_profile(&mut self, profile: Profile) {
        self.stop_signals.store_true();
        self.tx.try_send(Message::Profile { profile }).unwrap();
    }

    pub fn custom_effect(&self, effect: CustomEffect) {
        self.stop_signals.store_true();
        self.tx.send(Message::CustomEffect { effect }).unwrap();
    }

    /// Stop the current effect and play a four-zone frame animation.
    pub fn zone_animation(&self, animation: ZoneAnimation) {
        self.stop_signals.store_true();
        self.tx.send(Message::ZoneAnimation { animation }).unwrap();
    }

    /// Stop the current effect and turn off all four RGB zones.
    pub fn turn_off(&mut self) {
        self.stop_signals.store_true();
        self.tx.send(Message::Off).unwrap();
    }

    /// A cloneable handle for threads that need to change the lighting (e.g. the hotkey).
    pub fn handle(&self) -> ManagerHandle {
        ManagerHandle {
            tx: self.tx.clone(),
            stop_signals: self.stop_signals.clone(),
        }
    }

    pub fn shutdown(mut self) {
        self.stop_signals.store_true();
        self.tx.send(Message::Exit).unwrap();
        if let Some(handle) = self.inner_handle.take() {
            handle.join().unwrap();
        };
    }
}

/// Same commands as [`EffectManager`], usable from any thread.
#[derive(Clone)]
pub struct ManagerHandle {
    tx: Sender<Message>,
    stop_signals: StopSignals,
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
    fn turn_off(&mut self) {
        self.keyboard.set_effect(BaseEffects::Static).unwrap();
        self.keyboard.set_brightness(1).unwrap();
        self.keyboard.set_colors_to(&[0; 12]).unwrap();
        self.stop_signals.store_false();
    }

    fn play_zone_animation(&mut self, animation: &ZoneAnimation) {
        self.stop_signals.store_false();
        self.keyboard.set_effect(BaseEffects::Static).unwrap();
        self.keyboard.set_brightness(animation.brightness as u8 + 1).unwrap();

        let start = std::time::Instant::now();
        let mut last_sent: Option<[u8; 12]> = None;
        loop {
            if self.stop_signals.manager_stop_signal.load(Ordering::SeqCst) {
                return;
            }
            let (colors, wait) = animation.sample(start.elapsed().as_millis() as u64);
            if last_sent != Some(colors) {
                self.keyboard.set_colors_to(&colors).unwrap();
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
        self.last_profile = profile.clone();
        self.stop_signals.store_false();
        let mut rng = rng();

        if profile.effect.is_built_in() {
            let clamped_speed = self.clamp_speed(profile.speed);
            self.keyboard.set_speed(clamped_speed).unwrap();
        } else {
            // All custom effects rely on rapidly switching a static color
            self.keyboard.set_effect(BaseEffects::Static).unwrap();
        }

        self.keyboard.set_brightness(profile.brightness as u8 + 1).unwrap();

        self.apply_effect(&mut profile, &mut rng);
        self.stop_signals.store_false();
    }

    fn clamp_speed(&self, speed: u8) -> u8 {
        speed.clamp(SPEED_RANGE.min().unwrap(), SPEED_RANGE.max().unwrap())
    }

    fn apply_effect(&mut self, profile: &mut Profile, rng: &mut ThreadRng) {
        match profile.effect {
            Effects::Static => {
                self.keyboard.set_colors_to(&profile.rgb_array()).unwrap();
                self.keyboard.set_effect(BaseEffects::Static).unwrap();
            }
            Effects::Breath => {
                self.keyboard.set_colors_to(&profile.rgb_array()).unwrap();
                self.keyboard.set_effect(BaseEffects::Breath).unwrap();
            }
            Effects::Smooth => {
                self.keyboard.set_effect(BaseEffects::Smooth).unwrap();
            }
            Effects::Wave => {
                let effect = match profile.direction {
                    Direction::Left => BaseEffects::LeftWave,
                    Direction::Right => BaseEffects::RightWave,
                };
                self.keyboard.set_effect(effect).unwrap();
            }
            Effects::Lightning => lightning::play(self, profile, rng),
            Effects::AmbientLight { mut fps, mut saturation_boost } => {
                fps = fps.clamp(1, 60);
                saturation_boost = saturation_boost.clamp(0.0, 1.0);
                ambient::play(self, fps, saturation_boost);
            }
            Effects::SmoothWave { mode, clean_with_black } => {
                profile.rgb_zones = profile::arr_to_zones([255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 0, 255]);
                swipe::play(self, profile, mode, clean_with_black);
            }
            Effects::Swipe { mode, clean_with_black } => swipe::play(self, profile, mode, clean_with_black),
            Effects::Ripple => ripple::play(self, profile, false),
            Effects::RippleLit => ripple::play(self, profile, true),
            Effects::AudioVisualizer { sensitivity, random_colors } => audio::play(self, profile, sensitivity, random_colors),
            Effects::SystemMonitor => system_monitor::play(self, profile),
            Effects::WpmHeatMap => wpm::play(self, profile),
            Effects::Fire => custom::play_fire(self, profile),
            Effects::OceanWave => custom::play_ocean(self, profile),
            Effects::Meteor => custom::play_meteor(self, profile),
            Effects::Pomodoro { duration_mins } => pomodoro::play(self, profile, duration_mins),
            Effects::FrequencyVisualizer { sensitivity } => frequency_audio::play(self, profile, sensitivity),
        }
    }

    fn custom_effect(&mut self, custom_effect: &CustomEffect) {
        self.stop_signals.store_false();

        loop {
            for step in &custom_effect.effect_steps {
                self.keyboard.set_brightness(step.brightness).unwrap();
                match step.step_type {
                    EffectType::Set => {
                        self.keyboard.set_colors_to(&step.rgb_array).unwrap();
                    }
                    _ => {
                        self.keyboard.transition_colors_to(&step.rgb_array, step.steps, step.delay_between_steps).unwrap();
                    }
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
