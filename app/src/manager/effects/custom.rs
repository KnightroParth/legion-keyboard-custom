use std::{
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

use crate::{
    enums::Direction,
    manager::{profile::Profile, Inner},
};

/// Smooth 60 FPS wide rainbow wave so only ~2 neighboring colors cross the 4 zones at once
/// (matching hardware Wave without EC low-speed stutter or SmoothWave's 4-color block look).
pub fn play_wave(manager: &mut Inner, profile: &Profile) {
    let stop_signals = manager.stop_signals.clone();
    let start_time = Instant::now();
    let mut last_sent = [0u8; 12];
    let mut has_sent = false;

    let cycles_per_sec = match profile.speed.clamp(1, 4) {
        1 => 0.10_f64,
        2 => 0.20_f64,
        3 => 0.35_f64,
        _ => 0.55_f64,
    };

    while !stop_signals.manager_stop_signal.load(Ordering::SeqCst) {
        let elapsed = start_time.elapsed().as_secs_f64();
        let travel = elapsed * cycles_per_sec;
        let mut final_arr = [0u8; 12];

        for i in 0..4 {
            // ~0.065 hue shift per zone (~70 deg across all 4 zones) keeps ~2 colors on the keyboard at once.
            let zone_offset = i as f64 * 0.065;
            let hue = match profile.direction {
                Direction::Left => (travel + zone_offset).rem_euclid(1.0) as f32,
                Direction::Right => (zone_offset - travel).rem_euclid(1.0) as f32,
            };
            let rgb = hsv_to_rgb(hue, 1.0, 1.0);
            final_arr[i * 3] = rgb[0];
            final_arr[i * 3 + 1] = rgb[1];
            final_arr[i * 3 + 2] = rgb[2];
        }

        if !has_sent || final_arr != last_sent {
            if let Err(err) = manager.keyboard.set_colors_to(&final_arr) {
                eprintln!("Wave HID error: {err}");
                break;
            }
            last_sent = final_arr;
            has_sent = true;
        }
        thread::sleep(Duration::from_millis(16)); // ~60 FPS
    }
}

pub fn play_ocean(manager: &mut Inner, profile: &Profile) {
    let stop_signals = manager.stop_signals.clone();
    let start_time = Instant::now();
    let mut last_sent = [0u8; 12];
    let mut has_sent = false;

    while !stop_signals.manager_stop_signal.load(Ordering::SeqCst) {
        let elapsed = start_time.elapsed().as_secs_f32();
        let speed_mult = profile.speed.max(1) as f32 * 0.5;

        let mut final_arr: [u8; 12] = [0; 12];

        for i in 0..4 {
            // Sine wave based on position and time
            let phase = elapsed * speed_mult + (i as f32 * 0.8);
            let val = (phase.sin() + 1.0) / 2.0; // 0..1

            // Color: Deep Blue [0, 0, 150] to Teal [0, 200, 255]
            let r = 0;
            let g = (200.0 * val) as u8;
            let b = (150.0 + 105.0 * val) as u8;

            final_arr[i * 3] = r;
            final_arr[i * 3 + 1] = g;
            final_arr[i * 3 + 2] = b;
        }

        if let Err(err) = apply_brightness_and_send(manager, profile, &final_arr, &mut last_sent, &mut has_sent) {
            eprintln!("OceanWave HID error: {err}");
            break;
        }
        thread::sleep(Duration::from_millis(33)); // ~30 FPS
    }
}

pub fn play_meteor(manager: &mut Inner, profile: &Profile) {
    let stop_signals = manager.stop_signals.clone();
    let start_time = Instant::now();
    let mut last_sent = [0u8; 12];
    let mut has_sent = false;

    let meteor_color = profile.rgb_zones[0].rgb; // Use first zone color as meteor color

    while !stop_signals.manager_stop_signal.load(Ordering::SeqCst) {
        let elapsed = start_time.elapsed().as_secs_f32();
        let speed_mult = profile.speed.max(1) as f32 * 1.5;

        // Bounce position: 0 -> 3 -> 0
        let pos = (elapsed * speed_mult).sin().abs() * 3.0;

        let mut final_arr: [u8; 12] = [0; 12];

        for i in 0..4 {
            let dist = (i as f32 - pos).abs();
            let intensity = (1.0 - dist).max(0.1); // Trail effect

            final_arr[i * 3] = (meteor_color[0] as f32 * intensity) as u8;
            final_arr[i * 3 + 1] = (meteor_color[1] as f32 * intensity) as u8;
            final_arr[i * 3 + 2] = (meteor_color[2] as f32 * intensity) as u8;
        }

        if let Err(err) = apply_brightness_and_send(manager, profile, &final_arr, &mut last_sent, &mut has_sent) {
            eprintln!("Meteor HID error: {err}");
            break;
        }
        thread::sleep(Duration::from_millis(16)); // ~60 FPS
    }
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h6 = h * 6.0;
    let sector = h6.floor() as i32;
    let f = h6 - sector as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));

    let (r, g, b) = match sector.rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };

    [(r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8]
}

fn apply_brightness_and_send(
    manager: &mut Inner,
    profile: &Profile,
    arr: &[u8; 12],
    last_sent: &mut [u8; 12],
    has_sent: &mut bool,
) -> legion_rgb_driver::error::Result<()> {
    let mut final_arr = *arr;
    let brightness_mult = match profile.brightness {
        crate::enums::Brightness::Low => 0.5,
        crate::enums::Brightness::High => 1.0,
    };

    for byte in &mut final_arr {
        *byte = (*byte as f32 * brightness_mult) as u8;
    }

    if !*has_sent || final_arr != *last_sent {
        manager.keyboard.set_colors_to(&final_arr)?;
        *last_sent = final_arr;
        *has_sent = true;
    }

    Ok(())
}
