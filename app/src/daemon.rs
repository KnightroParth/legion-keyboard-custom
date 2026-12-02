//! Headless background service: `legion-kb-rgb daemon`.
//!
//! Keeps the keyboard lighting and the Super + Space slot cycle working without the GUI.
//! Only one process may drive the keyboard, so the two take turns:
//! - the daemon holds the keyboard while the GUI is not running;
//! - a starting GUI creates [`request_path`]; the daemon notices, releases the keyboard and waits;
//! - when the GUI exits (or crashes) its lock disappears and the daemon takes over again,
//!   restoring the lighting from the saved settings.

use std::{
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use crate::{
    battery::{self, PowerWatcher},
    hotkey_service,
    manager::{self, EffectManager, ManagerCreationError},
    osd::{Osd, OsdContent},
    persist::Settings,
    shortcut_listener::{Shortcut, ShortcutListener, BRIGHTNESS_LABEL, POLL_INTERVAL, SHORTCUT_LABEL},
};

/// Retry interval while the GUI owns the keyboard (or the keyboard is not ready yet).
const WAIT_INTERVAL: Duration = Duration::from_secs(2);
const REQUEST_CHECK: Duration = Duration::from_millis(500);
const DISPLAY_RETRY: Duration = Duration::from_secs(5);
/// Fallback poll; charger changes normally arrive instantly as kernel uevents.
const POWER_CHECK: Duration = Duration::from_secs(10);

/// File a GUI creates to ask the daemon to hand over the keyboard.
pub fn request_path() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("legion-kb-rgb-gui-request")
}

pub fn run() {
    eprintln!("Legion RGB daemon: started");
    let mut last_problem = String::new();
    loop {
        match EffectManager::new(manager::OperationMode::Gui) {
            Ok(manager) => {
                last_problem.clear();
                serve(manager);
                eprintln!("Legion RGB daemon: handed the keyboard to the app; waiting for it to close");
            }
            Err(err) => {
                let problem = if *err.current_context() == ManagerCreationError::InstanceAlreadyRunning {
                    "the app currently controls the keyboard".to_string()
                } else {
                    format!("keyboard not available: {}", err.current_context())
                };
                if problem != last_problem {
                    eprintln!("Legion RGB daemon: waiting ({problem})");
                    last_problem = problem;
                }
            }
        }
        thread::sleep(WAIT_INTERVAL);
    }
}

/// Drive the keyboard until a GUI asks for it.
fn serve(manager: EffectManager) {
    let request = request_path();
    let _ = fs::remove_file(&request);
    let handle = manager.handle();

    let settings = Settings::load();
    settings.keyboard_brightness.apply();
    eprintln!("Legion RGB daemon: restored {}", hotkey_service::restore(&settings, &handle));

    let osd = Osd::spawn();
    let mut listener: Option<ShortcutListener> = None;
    let mut next_display_try = Instant::now();
    let mut display_error_logged = false;
    let mut last_request_check = Instant::now();
    let mut power = PowerWatcher::default();
    let power_events = battery::PowerEvents::open();
    eprintln!("Legion RGB daemon: charger events: {}", if power_events.is_some() { "listening" } else { "unavailable, polling every 10 s" });
    let mut last_power_check = Instant::now() - POWER_CHECK;
    // While a battery cue plays: when to put the normal lighting back.
    let mut cue_until: Option<Instant> = None;

    loop {
        if listener.is_none() && Instant::now() >= next_display_try {
            match ShortcutListener::open() {
                Ok(l) => {
                    eprintln!("Legion RGB daemon: listening for {SHORTCUT_LABEL} and {BRIGHTNESS_LABEL}");
                    listener = Some(l);
                }
                Err(e) => {
                    if !display_error_logged {
                        eprintln!("Legion RGB daemon: {e}; retrying");
                        display_error_logged = true;
                    }
                    next_display_try = Instant::now() + DISPLAY_RETRY;
                }
            }
        }

        if let Some(l) = listener.as_mut() {
            if let Some(shortcut) = l.poll() {
                // Re-read from disk: the GUI may have changed slots or profiles since.
                let mut settings = Settings::load();
                let (result, popup) = match shortcut {
                    Shortcut::Cycle => {
                        let r = hotkey_service::cycle(&mut settings, Some(&handle));
                        (r, OsdContent::for_cycle(&settings))
                    }
                    Shortcut::Brightness => {
                        let r = hotkey_service::step_brightness(&mut settings, Some(&handle));
                        (r, OsdContent::for_brightness(&settings))
                    }
                };
                osd.show(popup);
                cue_until = None;
                settings.save();
                eprintln!("Legion RGB daemon: hotkey: {result}");
            }
        }

        let power_changed = power_events.as_ref().is_some_and(|e| e.changed());
        if power_changed || last_power_check.elapsed() >= POWER_CHECK {
            last_power_check = Instant::now();
            if let Some(event) = battery::read_state().and_then(|s| power.check(s)) {
                eprintln!("Legion RGB daemon: power ({}): {event:?}", if power_changed { "event" } else { "poll" });
                osd.show(OsdContent::for_power(&event));
                // Respect RGB Off: the popup still appears, the keyboard stays dark.
                if !Settings::load().lighting_off {
                    if let Some(animation) = battery::cue(&event) {
                        cue_until = Some(Instant::now() + Duration::from_millis(animation.total_ms() + 100));
                        handle.zone_animation(animation);
                    }
                }
            }
        }
        if cue_until.is_some_and(|t| Instant::now() >= t) {
            cue_until = None;
            hotkey_service::restore(&Settings::load(), &handle);
        }

        if last_request_check.elapsed() >= REQUEST_CHECK {
            last_request_check = Instant::now();
            if request.exists() {
                let _ = fs::remove_file(&request);
                break;
            }
        }
        thread::sleep(POLL_INTERVAL);
    }

    drop(listener);
    // Releases the HID device and the single-instance lock.
    manager.shutdown();
}
