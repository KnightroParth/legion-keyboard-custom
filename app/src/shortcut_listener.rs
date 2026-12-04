//! Global Super + Space detection on X11, shared by the GUI and the background daemon.
//!
//! Fn + Space is handled inside the keyboard firmware on the 15ARH7 and never reaches Linux
//! (verified with evdev/hidraw/XI2 captures), so the cycle uses Super + Space.
//! `XQueryKeymap` reads the global key state: no key grab, no input-device permissions, and it
//! works whether or not any window is visible.

use std::{
    ffi::CString,
    os::raw::c_char,
    ptr,
    time::{Duration, Instant},
};

use x11::xlib;

pub const SHORTCUT_LABEL: &str = "Super + Space";
pub const BRIGHTNESS_LABEL: &str = "Super + Shift + Space";

/// Which shortcut was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// Super + Space (or the keyboard-light key): next slot.
    Cycle,
    /// Super + Shift + Space: next brightness level.
    Brightness,
}
/// How often the key state is read.
pub const POLL_INTERVAL: Duration = Duration::from_millis(30);
const GUARD: Duration = Duration::from_millis(250);

pub struct ShortcutListener {
    display: *mut xlib::Display,
    space: usize,
    supers: Vec<usize>,
    shifts: Vec<usize>,
    kbd_light: usize,
    armed: bool,
    last_fire: Instant,
}

// The display connection is only ever used from the thread that owns the listener.
unsafe impl Send for ShortcutListener {}

impl ShortcutListener {
    pub fn open() -> Result<Self, String> {
        let display = unsafe { xlib::XOpenDisplay(ptr::null()) };
        if display.is_null() {
            return Err("could not open the X11 display".into());
        }
        let keycode_of = |name: &str| -> usize {
            let name = CString::new(name).unwrap();
            unsafe { xlib::XKeysymToKeycode(display, xlib::XStringToKeysym(name.as_ptr())) as usize }
        };
        let space = keycode_of("space");
        let supers: Vec<usize> = ["Super_L", "Super_R"].into_iter().map(keycode_of).filter(|&k| k != 0).collect();
        let shifts: Vec<usize> = ["Shift_L", "Shift_R"].into_iter().map(keycode_of).filter(|&k| k != 0).collect();
        // Kept for keyboards whose firmware does report the backlight key.
        let kbd_light = keycode_of("XF86KbdLightOnOff");
        if space == 0 || supers.is_empty() {
            unsafe {
                xlib::XCloseDisplay(display);
            }
            return Err("Super/Space keys are not mapped in this X11 session".into());
        }
        Ok(Self {
            display,
            space,
            supers,
            shifts,
            kbd_light,
            armed: true,
            last_fire: Instant::now() - Duration::from_secs(1),
        })
    }

    /// Read the key state once. Reports each press of a shortcut exactly once:
    /// it re-arms only after the keys are released, plus a short guard time.
    pub fn poll(&mut self) -> Option<Shortcut> {
        let mut keymap = [0 as c_char; 32];
        unsafe {
            xlib::XQueryKeymap(self.display, keymap.as_mut_ptr());
        }
        let is_down = |code: usize| code != 0 && (keymap[code / 8] as u8 & (1u8 << (code % 8))) != 0;

        let combo = is_down(self.space) && self.supers.iter().any(|&k| is_down(k));
        let pressed = combo || is_down(self.kbd_light);
        if pressed && self.armed && self.last_fire.elapsed() >= GUARD {
            self.armed = false;
            self.last_fire = Instant::now();
            let shift = self.shifts.iter().any(|&k| is_down(k));
            return Some(if combo && shift { Shortcut::Brightness } else { Shortcut::Cycle });
        }
        if !pressed && !is_down(self.space) {
            self.armed = true;
        }
        None
    }
}

impl Drop for ShortcutListener {
    fn drop(&mut self) {
        unsafe {
            xlib::XCloseDisplay(self.display);
        }
    }
}
