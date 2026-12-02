use crate::manager::{custom_effect::CustomEffect, profile::Profile, zone_animation::ZoneAnimation};
use serde::{Deserialize, Serialize};
use strum_macros::{Display, EnumIter, EnumString, IntoStaticStr};

#[derive(Clone, Copy, EnumString, Serialize, Deserialize, Display, EnumIter, Debug, IntoStaticStr, Default)]
pub enum Effects {
    #[default]
    Static,
    Breath,
    Smooth,
    Wave,
    Lightning,
    AmbientLight {
        fps: u8,
        saturation_boost: f32,
    },
    SmoothWave {
        mode: SwipeMode,
        clean_with_black: bool,
    },
    Swipe {
        mode: SwipeMode,
        clean_with_black: bool,
    },
    Ripple,
    RippleLit,
    AudioVisualizer {
        #[serde(default = "default_sensitivity")]
        sensitivity: f32,
        #[serde(default = "default_random_colors")]
        random_colors: bool,
    },
    SystemMonitor,
    WpmHeatMap,
    Fire,
    OceanWave,
    Meteor,
    Pomodoro {
        #[serde(default = "default_pomodoro_duration")]
        duration_mins: u32,
    },
    FrequencyVisualizer {
        #[serde(default = "default_sensitivity")]
        sensitivity: f32,
    },
}

fn default_pomodoro_duration() -> u32 {
    25
}

fn default_sensitivity() -> f32 {
    1.0
}

fn default_random_colors() -> bool {
    true
}

#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize, EnumIter, EnumString, PartialEq)]
pub enum SwipeMode {
    #[default]
    Change,
    Fill,
}

impl PartialEq for Effects {
    fn eq(&self, other: &Self) -> bool {
        core::mem::discriminant(self) == core::mem::discriminant(other)
    }
}

#[allow(dead_code)]
impl Effects {
    pub fn takes_color_array(self) -> bool {
        matches!(
            self,
            Self::Static
                | Self::Breath
                | Self::Lightning
                | Self::Swipe { .. }
                | Self::Ripple
                | Self::RippleLit
                | Self::AudioVisualizer { .. }
                | Self::Fire
                | Self::OceanWave
                | Self::Meteor
                | Self::Pomodoro { .. }
                | Self::FrequencyVisualizer { .. }
        )
    }

    pub fn takes_direction(self) -> bool {
        matches!(self, Self::Wave | Self::SmoothWave { .. } | Self::Swipe { .. })
    }

    pub fn takes_speed(self) -> bool {
        matches!(
            self,
            Self::Breath
                | Self::Smooth
                | Self::Wave
                | Self::Lightning
                | Self::SmoothWave { .. }
                | Self::Swipe { .. }
                | Self::Ripple
                | Self::RippleLit
                | Self::AudioVisualizer { .. }
                | Self::Fire
                | Self::OceanWave
                | Self::Meteor
                | Self::FrequencyVisualizer { .. }
        )
    }

    pub fn is_built_in(self) -> bool {
        matches!(self, Self::Static | Self::Breath | Self::Smooth | Self::Wave)
    }
}

#[derive(Clone, Copy, EnumString, Serialize, Deserialize, Debug, EnumIter, IntoStaticStr, PartialEq, Eq, Default)]
pub enum Direction {
    #[default]
    Left,
    Right,
}

#[derive(PartialEq, Eq, EnumIter, IntoStaticStr, Clone, Copy, Default, Serialize, Deserialize, Debug, Display, EnumString)]
pub enum Brightness {
    #[default]
    Low,
    High,
}

#[derive(Debug)]
pub enum Message {
    CustomEffect { effect: CustomEffect },
    Profile { profile: Profile },
    ZoneAnimation { animation: ZoneAnimation },
    Off,
    Exit,
}
