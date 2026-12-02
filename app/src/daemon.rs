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
    hotkey_service,
    manager::{self, EffectManager, ManagerCreationError},
    persist::Settings,
    shortcut_listener::{ShortcutListener, POLL_INTERVAL, SHORTCUT_LABEL},
};

/// Retry interval while the GUI owns the keyboard (or the keyboard is not ready yet).
const WAIT_INTERVAL: Duration = Duration::from_secs(2);
const REQUEST_CHECK: Duration = Duration::from_millis(500);
const DISPLAY_RETRY: Duration = Duration::from_secs(5);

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
    eprintln!("Legion RGB daemon: restored {}", hotkey_service::restore(&settings, &handle));

    let mut listener: Option<ShortcutListener> = None;
    let mut next_display_try = Instant::now();
    let mut display_error_logged = false;
    let mut last_request_check = Instant::now();

    loop {
        if listener.is_none() && Instant::now() >= next_display_try {
            match ShortcutListener::open() {
                Ok(l) => {
                    eprintln!("Legion RGB daemon: listening for {SHORTCUT_LABEL}");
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
            if l.poll() {
                // Re-read from disk: the GUI may have changed slots or profiles since.
                let mut settings = Settings::load();
                let result = hotkey_service::cycle(&mut settings, Some(&handle));
                settings.save();
                eprintln!("Legion RGB daemon: hotkey: {result}");
            }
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
