//! Battery-aware lighting cues for the background service.
//!
//! Reads the standard power-supply class in sysfs (no privileges needed, devices discovered by
//! their `type`, never by fixed names). Emits an event when the charger is plugged in or
//! unplugged, and when the battery drops past 20 %, 10 % or 5 % while discharging. Each event
//! has a short, non-looping zone animation; the caller restores the normal lighting afterwards.

use std::{
    fs, mem,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::Path,
};

use crate::{
    enums::Brightness,
    manager::zone_animation::{ZoneAnimation, ZoneFrame},
};

const POWER_SUPPLY: &str = "/sys/class/power_supply";
const LOW_LEVELS: [u8; 3] = [5, 10, 20];
/// Optional: a file holding the charge limit in percent, for setups where a helper emulates a
/// limit the firmware does not offer (e.g. 90 % on Lenovo models that only have Long_Life = 80 %).
const LIMIT_FILE_ENV: &str = "LEGION_CHARGE_LIMIT_FILE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerState {
    pub on_ac: bool,
    pub percent: u8,
    /// Charge limit in percent (80, 90 or 100), if known.
    pub limit: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerEvent {
    Plugged(PowerState),
    Unplugged(PowerState),
    /// Dropped to or below this warning level while on battery.
    Low(PowerState, u8),
}

fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

/// Current charger and battery state, or `None` when the machine has no battery.
pub fn read_state() -> Option<PowerState> {
    let mut state = read_state_from(Path::new(POWER_SUPPLY))?;
    let from_file = std::env::var_os(LIMIT_FILE_ENV).and_then(|f| read(Path::new(&f))).and_then(|l| l.parse::<u8>().ok());
    if let Some(limit) = from_file.filter(|l| (50..=100).contains(l)) {
        state.limit = Some(limit);
    }
    Some(state)
}

fn read_state_from(root: &Path) -> Option<PowerState> {
    let mut on_ac = None;
    let mut battery = None;
    for entry in fs::read_dir(root).ok()?.flatten() {
        let dir = entry.path();
        match read(&dir.join("type")).as_deref() {
            Some("Mains") => on_ac = Some(on_ac.unwrap_or(false) || read(&dir.join("online")).as_deref() == Some("1")),
            Some("Battery") if battery.is_none() && read(&dir.join("present")).as_deref() != Some("0") => {
                let percent = read(&dir.join("capacity")).and_then(|c| c.parse::<u8>().ok())?;
                // Standard kernel threshold if the driver has one; otherwise Lenovo's
                // conservation mode (charge type Long_Life) is a fixed 80 % stop.
                let limit = read(&dir.join("charge_control_end_threshold"))
                    .and_then(|t| t.parse::<u8>().ok())
                    .or_else(|| read(&dir.join("charge_types")).map(|t| if t.contains("[Long_Life]") { 80 } else { 100 }));
                let charging = read(&dir.join("status")).as_deref() == Some("Charging");
                battery = Some((percent.min(100), limit, charging));
            }
            _ => {}
        }
    }
    let (percent, limit, charging) = battery?;
    Some(PowerState {
        on_ac: on_ac.unwrap_or(charging),
        percent,
        limit,
    })
}

/// Kernel uevent listener (NETLINK_KOBJECT_UEVENT, read-only, no privileges) so a charger
/// plug or unplug is noticed within one loop tick instead of at the next poll.
pub struct PowerEvents {
    socket: OwnedFd,
}

impl PowerEvents {
    pub fn open() -> Option<Self> {
        unsafe {
            let fd = libc::socket(libc::AF_NETLINK, libc::SOCK_DGRAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC, libc::NETLINK_KOBJECT_UEVENT);
            if fd < 0 {
                return None;
            }
            let socket = OwnedFd::from_raw_fd(fd);
            let mut addr: libc::sockaddr_nl = mem::zeroed();
            addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
            addr.nl_groups = 1; // kernel broadcast group
            if libc::bind(fd, &addr as *const libc::sockaddr_nl as *const libc::sockaddr, mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t) != 0 {
                return None;
            }
            Some(Self { socket })
        }
    }

    /// True if any power-supply uevent arrived since the last call. Never blocks.
    pub fn changed(&self) -> bool {
        let mut buf = [0u8; 4096];
        let mut changed = false;
        loop {
            let n = unsafe { libc::recv(self.socket.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
            if n <= 0 {
                return changed;
            }
            changed |= buf[..n as usize].split(|&b| b == 0).any(|field| field == b"SUBSYSTEM=power_supply");
        }
    }
}

/// Turns successive [`PowerState`] samples into events. The first sample only sets the baseline.
#[derive(Default)]
pub struct PowerWatcher {
    last: Option<PowerState>,
    /// Lowest warning level already shown during this discharge.
    warned: Option<u8>,
}

fn low_level(percent: u8) -> Option<u8> {
    LOW_LEVELS.into_iter().find(|&level| percent <= level)
}

impl PowerWatcher {
    pub fn check(&mut self, state: PowerState) -> Option<PowerEvent> {
        let previous = self.last.replace(state);
        if state.on_ac {
            self.warned = None;
        }
        let Some(previous) = previous else {
            if !state.on_ac {
                self.warned = low_level(state.percent);
            }
            return None;
        };
        if state.on_ac && !previous.on_ac {
            return Some(PowerEvent::Plugged(state));
        }
        if !state.on_ac && previous.on_ac {
            self.warned = low_level(state.percent);
            return Some(PowerEvent::Unplugged(state));
        }
        if !state.on_ac {
            if let Some(level) = low_level(state.percent) {
                if self.warned.map_or(true, |w| level < w) {
                    self.warned = Some(level);
                    return Some(PowerEvent::Low(state, level));
                }
            }
        }
        None
    }
}

fn frame(zones: [[u8; 3]; 4], duration_ms: u32, fade: bool) -> ZoneFrame {
    ZoneFrame { zones, duration_ms, fade }
}

/// The one-shot animation for an event, if it has one.
pub fn cue(event: &PowerEvent) -> Option<ZoneAnimation> {
    const OFF: [u8; 3] = [0, 0, 0];
    let frames = match *event {
        PowerEvent::Plugged(_) => {
            let g = [0, 255, 90];
            vec![
                frame([g, OFF, OFF, OFF], 280, false),
                frame([g, g, OFF, OFF], 280, false),
                frame([g, g, g, OFF], 280, false),
                // Hold full green, then fade out slowly before the normal lighting returns.
                frame([g; 4], 1500, false),
                frame([g; 4], 900, true),
                frame([[0, 40, 15]; 4], 150, false),
            ]
        }
        PowerEvent::Low(_, level) => {
            let c = if level <= 10 { [255, 0, 0] } else { [255, 120, 0] };
            let mut frames = Vec::new();
            for _ in 0..3 {
                frames.push(frame([OFF; 4], 250, true));
                frames.push(frame([c; 4], 350, true));
            }
            frames.push(frame([OFF; 4], 200, false));
            frames
        }
        PowerEvent::Unplugged(_) => return None,
    };
    Some(ZoneAnimation {
        name: "Battery cue".into(),
        frames,
        looping: false,
        brightness: Brightness::High,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(on_ac: bool, percent: u8) -> PowerState {
        PowerState { on_ac, percent, limit: None }
    }

    #[test]
    fn events_for_plug_unplug_and_each_low_level_once() {
        let mut w = PowerWatcher::default();
        assert_eq!(w.check(s(true, 50)), None, "first sample is only the baseline");
        assert_eq!(w.check(s(false, 50)), Some(PowerEvent::Unplugged(s(false, 50))));
        assert_eq!(w.check(s(false, 21)), None);
        assert_eq!(w.check(s(false, 20)), Some(PowerEvent::Low(s(false, 20), 20)));
        assert_eq!(w.check(s(false, 19)), None, "20 % warning is shown once");
        assert_eq!(w.check(s(false, 10)), Some(PowerEvent::Low(s(false, 10), 10)));
        assert_eq!(w.check(s(false, 4)), Some(PowerEvent::Low(s(false, 4), 5)));
        assert_eq!(w.check(s(false, 3)), None);
        assert_eq!(w.check(s(true, 3)), Some(PowerEvent::Plugged(s(true, 3))));
        assert_eq!(w.check(s(false, 15)), Some(PowerEvent::Unplugged(s(false, 15))));
        assert_eq!(w.check(s(false, 14)), None, "already below 20 % when unplugged: no repeat");
        assert_eq!(w.check(s(false, 10)), Some(PowerEvent::Low(s(false, 10), 10)));
    }

    #[test]
    fn starting_low_on_battery_does_not_warn_immediately() {
        let mut w = PowerWatcher::default();
        assert_eq!(w.check(s(false, 13)), None);
        assert_eq!(w.check(s(false, 12)), None);
        assert_eq!(w.check(s(false, 9)), Some(PowerEvent::Low(s(false, 9), 10)));
    }

    #[test]
    fn reads_sysfs_layout() {
        let dir = std::env::temp_dir().join(format!("legion-battery-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for (name, files) in [
            ("ACAD", vec![("type", "Mains"), ("online", "0")]),
            (
                "BAT1",
                vec![
                    ("type", "Battery"),
                    ("present", "1"),
                    ("capacity", "13"),
                    ("status", "Discharging"),
                    ("charge_types", "Fast Standard [Long_Life]"),
                ],
            ),
            ("ucsi-source-psy-USBC000:001", vec![("type", "USB"), ("online", "0")]),
        ] {
            fs::create_dir_all(dir.join(name)).unwrap();
            for (f, v) in files {
                fs::write(dir.join(name).join(f), v).unwrap();
            }
        }
        assert_eq!(
            read_state_from(&dir),
            Some(PowerState {
                on_ac: false,
                percent: 13,
                limit: Some(80)
            })
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cues_are_one_shot() {
        for e in [PowerEvent::Plugged(s(true, 5)), PowerEvent::Low(s(false, 20), 20), PowerEvent::Low(s(false, 5), 5)] {
            let a = cue(&e).unwrap();
            assert!(!a.looping);
            assert!(a.total_ms() < 6000);
        }
        assert!(cue(&PowerEvent::Unplugged(s(false, 50))).is_none());
    }
}
