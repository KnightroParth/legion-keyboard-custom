use error::{RangeError, RangeErrorKind, Result};
use hidapi::{HidApi, HidDevice};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

pub mod error;

/// Keyboard-wide output level applied on top of whatever an effect requests:
/// 2 = as requested, 1 = force hardware brightness Low, 0 = Low with colours scaled to [`DIM_PERCENT`].
/// Only changes the brightness byte and colour bytes of the documented 0xCC report.
static OUTPUT_LEVEL: AtomicU8 = AtomicU8::new(2);
const DIM_PERCENT: u16 = 30;

pub fn set_output_level(level: u8) {
    OUTPUT_LEVEL.store(level.min(2), Ordering::SeqCst);
}

const KNOWN_DEVICE_INFOS: [(u16, u16, u16, u16); 12] = [
    (0x048d, 0xc995, 0xff89, 0x00cc), // 2024 Pro
    (0x048d, 0xc994, 0xff89, 0x00cc), // 2024
    (0x048d, 0xc993, 0xff89, 0x00cc), // 2024 LOQ
    (0x048d, 0xc986, 0xff89, 0x00cc), // 2023 LOQ 15IRH8/16IRH8
    (0x048d, 0xc985, 0xff89, 0x00cc), // 2023 Pro
    (0x048d, 0xc984, 0xff89, 0x00cc), // 2023
    (0x048d, 0xc983, 0xff89, 0x00cc), // 2023 LOQ
    (0x048d, 0xc975, 0xff89, 0x00cc), // 2022
    (0x048d, 0xc973, 0xff89, 0x00cc), // 2022 Ideapad
    (0x048d, 0xc965, 0xff89, 0x00cc), // 2021
    (0x048d, 0xc963, 0xff89, 0x00cc), // 2021 Ideapad
    (0x048d, 0xc955, 0xff89, 0x00cc), // 2020
];

pub const SPEED_RANGE: std::ops::RangeInclusive<u8> = 1..=4;
pub const BRIGHTNESS_RANGE: std::ops::RangeInclusive<u8> = 1..=2;
pub const ZONE_RANGE: std::ops::RangeInclusive<u8> = 0..=3;

pub enum BaseEffects {
    Static,
    Breath,
    Smooth,
    LeftWave,
    RightWave,
}

pub struct LightingState {
    effect_type: BaseEffects,
    speed: u8,
    brightness: u8,
    rgb_values: [u8; 12],
}

pub struct Keyboard {
    keyboard_hid: HidDevice,
    current_state: LightingState,
    stop_signal: Arc<AtomicBool>,
    color_observer: Option<Arc<[AtomicU32; 4]>>,
}

#[allow(dead_code)]
impl Keyboard {
    fn build_payload(&self) -> Result<[u8; 33]> {
        let keyboard_state = &self.current_state;

        if !SPEED_RANGE.contains(&keyboard_state.speed) {
            return Err(RangeError { kind: RangeErrorKind::Speed }.into());
        }
        if !BRIGHTNESS_RANGE.contains(&keyboard_state.brightness) {
            return Err(RangeError { kind: RangeErrorKind::Brightness }.into());
        }

        let mut payload: [u8; 33] = [0; 33];
        payload[0] = 0xcc;
        payload[1] = 0x16;
        payload[2] = match keyboard_state.effect_type {
            BaseEffects::Static => 0x01,
            BaseEffects::Breath => 0x03,
            BaseEffects::Smooth => 0x06,
            BaseEffects::LeftWave => {
                payload[19] = 0x1;
                0x04
            }
            BaseEffects::RightWave => {
                payload[18] = 0x1;
                0x04
            }
        };

        let level = OUTPUT_LEVEL.load(Ordering::SeqCst);
        payload[3] = keyboard_state.speed;
        payload[4] = if level < 2 { *BRIGHTNESS_RANGE.start() } else { keyboard_state.brightness };

        if let BaseEffects::Static | BaseEffects::Breath = keyboard_state.effect_type {
            for (out, &value) in payload[5..(12 + 5)].iter_mut().zip(&keyboard_state.rgb_values) {
                *out = if level == 0 { (u16::from(value) * DIM_PERCENT / 100) as u8 } else { value };
            }
        };

        Ok(payload)
    }

    pub fn set_color_observer(&mut self, observer: Arc<[AtomicU32; 4]>) {
        self.color_observer = Some(observer);
    }

    pub fn refresh(&mut self) -> Result<()> {
        let payload = self.build_payload()?;

        self.keyboard_hid.send_feature_report(&payload)?;

        if let Some(observer) = &self.color_observer {
            if matches!(self.current_state.effect_type, BaseEffects::Static | BaseEffects::Breath) {
                for (zone, slot) in observer.iter().enumerate() {
                    let base = 5 + zone * 3;
                    let packed = (u32::from(payload[base]) << 16) | (u32::from(payload[base + 1]) << 8) | u32::from(payload[base + 2]);
                    slot.store(packed, Ordering::Relaxed);
                }
            }
        }

        Ok(())
    }

    pub fn set_effect(&mut self, effect: BaseEffects) -> Result<()> {
        self.current_state.effect_type = effect;
        self.refresh()?;

        Ok(())
    }

    pub fn set_speed(&mut self, speed: u8) -> Result<()> {
        if !SPEED_RANGE.contains(&speed) {
            return Err(RangeError { kind: RangeErrorKind::Speed }.into());
        }

        self.current_state.speed = speed;
        self.refresh()?;

        Ok(())
    }

    pub fn set_brightness(&mut self, brightness: u8) -> Result<()> {
        if !BRIGHTNESS_RANGE.contains(&brightness) {
            return Err(RangeError { kind: RangeErrorKind::Brightness }.into());
        }
        let brightness = brightness.clamp(BRIGHTNESS_RANGE.min().unwrap(), BRIGHTNESS_RANGE.max().unwrap());
        self.current_state.brightness = brightness;
        self.refresh()?;

        Ok(())
    }

    pub fn set_zone_by_index(&mut self, zone_index: u8, new_values: [u8; 3]) -> Result<()> {
        if !ZONE_RANGE.contains(&zone_index) {
            return Err(RangeError { kind: RangeErrorKind::Zone }.into());
        }

        for (i, _) in new_values.iter().enumerate() {
            let full_index = (zone_index * 3 + i as u8) as usize;
            self.current_state.rgb_values[full_index] = new_values[i];
        }
        self.refresh()?;

        Ok(())
    }

    pub fn set_colors_to(&mut self, new_values: &[u8; 12]) -> Result<()> {
        if let BaseEffects::Static | BaseEffects::Breath = self.current_state.effect_type {
            for (i, _) in new_values.iter().enumerate() {
                self.current_state.rgb_values[i] = new_values[i];
            }
            self.refresh()?;
        }

        Ok(())
    }

    pub fn solid_set_colors_to(&mut self, new_values: [u8; 3]) -> Result<()> {
        if let BaseEffects::Static | BaseEffects::Breath = self.current_state.effect_type {
            for i in (0..12).step_by(3) {
                self.current_state.rgb_values[i] = new_values[0];
                self.current_state.rgb_values[i + 1] = new_values[1];
                self.current_state.rgb_values[i + 2] = new_values[2];
            }
            self.refresh()?;
        }

        Ok(())
    }

    pub fn transition_colors_to(&mut self, target_colors: &[u8; 12], steps: u8, delay_between_steps: u64) -> Result<()> {
        if let BaseEffects::Static | BaseEffects::Breath = self.current_state.effect_type {
            if steps == 0 {
                return self.set_colors_to(target_colors);
            }
            let mut new_values = self.current_state.rgb_values.map(f32::from);
            let mut color_differences: [f32; 12] = [0.0; 12];
            for index in 0..12 {
                color_differences[index] = (f32::from(target_colors[index]) - f32::from(self.current_state.rgb_values[index])) / f32::from(steps);
            }
            if !self.stop_signal.load(Ordering::SeqCst) {
                for _step_num in 1..=steps {
                    if self.stop_signal.load(Ordering::SeqCst) {
                        break;
                    }
                    for (index, _) in color_differences.iter().enumerate() {
                        new_values[index] += color_differences[index];
                    }
                    let mapped = new_values.map(|val| val.round().clamp(0.0, 255.0) as u8);
                    if mapped != self.current_state.rgb_values {
                        self.current_state.rgb_values = mapped;
                        self.refresh()?;
                    }
                    thread::sleep(Duration::from_millis(delay_between_steps));
                }
                if !self.stop_signal.load(Ordering::SeqCst) && self.current_state.rgb_values != *target_colors {
                    self.set_colors_to(target_colors)?;
                }
            }
        }

        Ok(())
    }
}

pub fn get_keyboard(stop_signal: Arc<AtomicBool>) -> Result<Keyboard> {
    let api: HidApi = HidApi::new()?;

    let info = api
        .device_list()
        .find(|d| {
            #[cfg(target_os = "windows")]
            {
                let info_tuple = (d.vendor_id(), d.product_id(), d.usage_page(), d.usage());

                KNOWN_DEVICE_INFOS.iter().any(|known| known == &info_tuple)
            }

            #[cfg(target_os = "linux")]
            {
                let info_tuple = (d.vendor_id(), d.product_id(), d.usage_page(), d.usage());

                KNOWN_DEVICE_INFOS.iter().any(|known| known == &info_tuple)
            }
        })
        .ok_or(error::Error::DeviceNotFound)?;

    let keyboard_hid: HidDevice = info.open_device(&api)?;
    let current_state: LightingState = LightingState {
        effect_type: BaseEffects::Static,
        speed: 1,
        brightness: 1,
        rgb_values: [0; 12],
    };

    let keyboard = Keyboard {
        keyboard_hid,
        current_state,
        stop_signal,
        color_observer: None,
    };

    // Do not send the default all-zero state on startup.
    // Preserve the keyboard's current lighting until the user selects an effect.
    Ok(keyboard)
}

pub fn find_possible_keyboards() -> Result<Vec<String>> {
    let api: HidApi = HidApi::new()?;

    let mut list = api
        .device_list()
        .filter(|d| d.vendor_id() == 0x048d)
        .map(|d| format!("{:#06x}:{:#06x}", d.vendor_id(), d.product_id()))
        .collect::<Vec<String>>();

    list.dedup();
    Ok(list)
}
