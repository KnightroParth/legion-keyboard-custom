//! Frame-based animations for the four hardware RGB zones.
//!
//! The 15ARH7 keyboard controller (048d:c973) exposes exactly four colour zones
//! through HID report 0xCC, so a "frame" here is four RGB colours plus timing.
//! This module is pure data + timing maths; it never talks to the HID device.

use serde::{Deserialize, Serialize};

use crate::enums::Brightness;

pub const ZONE_COUNT: usize = 4;
pub const MIN_FRAME_MS: u32 = 50;
pub const MAX_FRAME_MS: u32 = 10_000;
/// Refresh interval while a fade is in progress (~30 fps).
pub const FADE_TICK_MS: u64 = 33;

fn default_duration() -> u32 {
    500
}

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct ZoneFrame {
    pub zones: [[u8; 3]; ZONE_COUNT],
    #[serde(default = "default_duration")]
    pub duration_ms: u32,
    /// Blend from this frame's colours towards the next frame's over `duration_ms`.
    #[serde(default)]
    pub fade: bool,
}

impl Default for ZoneFrame {
    fn default() -> Self {
        Self {
            zones: [[0; 3]; ZONE_COUNT],
            duration_ms: default_duration(),
            fade: false,
        }
    }
}

impl ZoneFrame {
    pub fn rgb_array(&self) -> [u8; 12] {
        let mut out = [0; 12];
        for (i, zone) in self.zones.iter().enumerate() {
            out[i * 3..i * 3 + 3].copy_from_slice(zone);
        }
        out
    }

    fn duration(&self) -> u64 {
        u64::from(self.duration_ms.clamp(MIN_FRAME_MS, MAX_FRAME_MS))
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct ZoneAnimation {
    pub name: String,
    pub frames: Vec<ZoneFrame>,
    #[serde(default = "default_true")]
    pub looping: bool,
    #[serde(default)]
    pub brightness: Brightness,
}

fn default_true() -> bool {
    true
}

impl ZoneAnimation {
    pub fn new(name: String) -> Self {
        Self {
            name,
            frames: vec![ZoneFrame::default()],
            looping: true,
            brightness: Brightness::High,
        }
    }

    pub fn total_ms(&self) -> u64 {
        self.frames.iter().map(ZoneFrame::duration).sum()
    }

    /// Colours to show `t_ms` after the animation started, and how many ms
    /// until the output can next change. `None` for the delay means the output
    /// is final (non-looping animation finished, or a single static frame).
    pub fn sample(&self, t_ms: u64) -> ([u8; 12], Option<u64>) {
        let Some(last) = self.frames.last() else {
            return ([0; 12], None);
        };
        let total = self.total_ms();
        if self.frames.len() == 1 && !last.fade {
            return (last.rgb_array(), None);
        }
        let t = if self.looping {
            t_ms % total
        } else if t_ms >= total {
            return (last.rgb_array(), None);
        } else {
            t_ms
        };

        let mut start = 0;
        for (i, frame) in self.frames.iter().enumerate() {
            let len = frame.duration();
            if t < start + len {
                let into = t - start;
                let remaining = len - into;
                if !frame.fade {
                    return (frame.rgb_array(), Some(remaining));
                }
                let next = match self.frames.get(i + 1) {
                    Some(next) => next,
                    None if self.looping => &self.frames[0],
                    None => frame,
                };
                let ratio = into as f32 / len as f32;
                let (a, b) = (frame.rgb_array(), next.rgb_array());
                let mut out = [0; 12];
                for c in 0..12 {
                    out[c] = (f32::from(a[c]) + (f32::from(b[c]) - f32::from(a[c])) * ratio).round() as u8;
                }
                return (out, Some(remaining.min(FADE_TICK_MS)));
            }
            start += len;
        }
        (last.rgb_array(), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(c: u8, ms: u32, fade: bool) -> ZoneFrame {
        ZoneFrame {
            zones: [[c, 0, 0]; 4],
            duration_ms: ms,
            fade,
        }
    }

    fn anim(frames: Vec<ZoneFrame>, looping: bool) -> ZoneAnimation {
        ZoneAnimation {
            name: "t".into(),
            frames,
            looping,
            brightness: Brightness::High,
        }
    }

    #[test]
    fn steps_through_frames_and_reports_wait() {
        let a = anim(vec![frame(10, 100, false), frame(20, 200, false)], true);
        assert_eq!(a.sample(0), (frame(10, 0, false).rgb_array(), Some(100)));
        assert_eq!(a.sample(150).0[0], 20);
        assert_eq!(a.sample(150).1, Some(150));
        // loops
        assert_eq!(a.sample(300).0[0], 10);
        assert_eq!(a.sample(1_050).0[0], 20);
    }

    #[test]
    fn non_looping_holds_last_frame() {
        let a = anim(vec![frame(10, 100, false), frame(20, 100, false)], false);
        assert_eq!(a.sample(5_000), (frame(20, 0, false).rgb_array(), None));
    }

    #[test]
    fn fade_interpolates_towards_next_frame() {
        let a = anim(vec![frame(0, 100, true), frame(200, 100, false)], true);
        assert_eq!(a.sample(50).0[0], 100);
        assert_eq!(a.sample(50).1, Some(FADE_TICK_MS));
    }

    #[test]
    fn single_static_frame_needs_no_ticks() {
        let a = anim(vec![frame(7, 100, false)], true);
        assert_eq!(a.sample(12_345).1, None);
    }

    #[test]
    fn durations_are_clamped() {
        let a = anim(vec![frame(1, 0, false), frame(2, u32::MAX, false)], true);
        assert_eq!(a.total_ms(), u64::from(MIN_FRAME_MS + MAX_FRAME_MS));
    }

    #[test]
    fn empty_animation_is_black() {
        assert_eq!(anim(vec![], true).sample(0), ([0; 12], None));
    }
}
