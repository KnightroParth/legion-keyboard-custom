use std::{
    sync::atomic::Ordering,
    thread,
    time::Duration,
};

use rand::{rng, Rng};

use crate::manager::{profile::Profile, Inner};

pub fn play_fire(manager: &mut Inner, profile: &Profile) {
    let stop_signals = manager.stop_signals.clone();
    let mut rng = rng();

    while !stop_signals.manager_stop_signal.load(Ordering::SeqCst) {
        let mut final_arr: [u8; 12] = [0; 12];

        for i in 0..4 {
            // Randomly choose between Red, Orange, Yellow
            let r = rng.random_range(200..=255);
            let g = rng.random_range(0..=150);
            let b = 0;

            final_arr[i * 3] = r;
            final_arr[i * 3 + 1] = g;
            final_arr[i * 3 + 2] = b;
        }

        let brightness_mult = match profile.brightness {
            crate::enums::Brightness::Low => 0.5,
            crate::enums::Brightness::High => 1.0,
        };
        for i in 0..12 {
            final_arr[i] = (final_arr[i] as f32 * brightness_mult) as u8;
        }
        let _ = manager.keyboard.set_colors_to(&final_arr);

        let wait = (150 / profile.speed.max(1)) as u64;
        thread::sleep(Duration::from_millis(wait));
    }
}
