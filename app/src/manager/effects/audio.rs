use std::{
    collections::VecDeque,
    sync::{atomic::Ordering, Arc},
    thread,
    time::{Duration, Instant},
};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rand::{rng, Rng};

use crate::manager::{profile::Profile, Inner};

pub fn play(manager: &mut Inner, profile: &Profile, sensitivity: f32, random_colors: bool) {
    let stop_signals = manager.stop_signals.clone();

    let volume = Arc::new(std::sync::Mutex::new(0.0f32));
    let volume_clone = volume.clone();

    let host = cpal::default_host();

    #[cfg(target_os = "windows")]
    let device = match host.output_devices() {
        Ok(mut devices) => devices
            .find(|d| d.name().map(|n| n.contains("Default") || n.contains("Stereo Mix")).unwrap_or(false))
            .or_else(|| host.default_output_device()),
        Err(err) => {
            eprintln!("AudioVisualizer: failed to list output devices: {err}");
            return;
        }
    };

    #[cfg(not(target_os = "windows"))]
    let device = host.default_input_device();

    let Some(device) = device else {
        eprintln!("AudioVisualizer: no audio device found.");
        return;
    };

    #[cfg(target_os = "windows")]
    let config_res = device.default_output_config();
    #[cfg(not(target_os = "windows"))]
    let config_res = device.default_input_config();

    let config = match config_res {
        Ok(c) => c,
        Err(err) => {
            eprintln!("AudioVisualizer: failed to get audio config: {err}");
            return;
        }
    };

    let stream = match device.build_input_stream(
        &config.into(),
        move |data: &[f32], _: &cpal::InputCallbackInfo| {
            let mut max_abs = 0.0f32;
            for &sample in data {
                max_abs = max_abs.max(sample.abs());
            }
            if let Ok(mut v) = volume_clone.lock() {
                // Smooth input volume slightly to avoid jitter
                *v = (*v * 0.4) + (max_abs * 0.6);
            }
        },
        |err| eprintln!("AudioVisualizer stream error: {err}"),
        None,
    ) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("AudioVisualizer: failed to build audio stream: {err}");
            return;
        }
    };

    if let Err(err) = stream.play() {
        eprintln!("AudioVisualizer: failed to start audio stream: {err}");
        return;
    }

    let mut rng = rng();
    let mut zone_intensities = [0.0f32; 4];
    let mut zone_colors = [[0u8; 3]; 4];

    for color in &mut zone_colors {
        *color = [rng.random_range(0..=255), rng.random_range(0..=255), rng.random_range(0..=255)];
    }

    let mut last_update = Instant::now();
    let mut vol_history: VecDeque<f32> = VecDeque::with_capacity(30);
    let mut beat_cooldown = Instant::now();
    let mut last_sent = [0u8; 12];
    let mut has_sent = false;

    while !stop_signals.manager_stop_signal.load(Ordering::SeqCst) {
        let now = Instant::now();
        let dt = now.duration_since(last_update).as_secs_f32();
        last_update = now;

        let current_volume = if let Ok(v) = volume.lock() { *v } else { 0.0 };

        // Rolling average for beat detection
        vol_history.push_back(current_volume);
        if vol_history.len() > 30 {
            vol_history.pop_front();
        }
        let avg_vol: f32 = vol_history.iter().sum::<f32>() / vol_history.len() as f32;

        // Peak detection (Beat)
        let is_beat = current_volume > avg_vol * 1.3 && current_volume > 0.05 && beat_cooldown.elapsed() > Duration::from_millis(80);

        if is_beat {
            beat_cooldown = now;
            for i in 0..4 {
                zone_intensities[i] = 1.0;
                if random_colors {
                    zone_colors[i] = [rng.random_range(0..=255), rng.random_range(0..=255), rng.random_range(0..=255)];
                }
            }
        }

        let decay_rate = 6.0;
        let sens_adj = (sensitivity / 25.0).max(0.1);

        let mut final_arr: [u8; 12] = [0; 12];
        for i in 0..4 {
            zone_intensities[i] = (zone_intensities[i] - dt * decay_rate).max(current_volume * sens_adj);
            let intensity = zone_intensities[i].clamp(0.0, 1.0);
            manager.telemetry.audio_bands[i].store((intensity * 1000.0) as u16, Ordering::Relaxed);

            let brightness_mult = match profile.brightness {
                crate::enums::Brightness::Low => 0.5,
                crate::enums::Brightness::High => 1.0,
            };

            let color = if random_colors {
                zone_colors[i]
            } else {
                profile.rgb_zones[i].rgb
            };

            final_arr[i * 3] = (color[0] as f32 * intensity * brightness_mult) as u8;
            final_arr[i * 3 + 1] = (color[1] as f32 * intensity * brightness_mult) as u8;
            final_arr[i * 3 + 2] = (color[2] as f32 * intensity * brightness_mult) as u8;
        }

        if !has_sent || final_arr != last_sent {
            if let Err(err) = manager.keyboard.set_colors_to(&final_arr) {
                eprintln!("AudioVisualizer HID error: {err}");
                break;
            }
            last_sent = final_arr;
            has_sent = true;
        }

        // ~60 FPS update rate for smooth visuals
        thread::sleep(Duration::from_millis(16));
    }

    drop(stream);
}
