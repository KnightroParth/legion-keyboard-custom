use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

use device_query::{DeviceEvents, DeviceEventsHandler};

use crate::manager::{profile::Profile, Inner};

pub fn play(manager: &mut Inner, profile: &Profile) {
    let stop_signals = manager.stop_signals.clone();
    let kill_thread = Arc::new(AtomicBool::new(false));
    let exit_thread = kill_thread.clone();

    let (tx, rx) = crossbeam_channel::unbounded::<Instant>();

    thread::spawn(move || {
        let event_handler = DeviceEventsHandler::new(Duration::from_millis(10)).unwrap_or(DeviceEventsHandler {});
        let tx_clone = tx.clone();

        let _press_guard = event_handler.on_key_down(move |_| {
            let _ = tx_clone.send(Instant::now());
        });

        while !exit_thread.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(50));
        }
    });

    let mut key_times = Vec::new();
    let window_duration = Duration::from_secs(4);
    let mut smoothed_wpm = 0.0f32;
    let mut last_sent = [0u8; 12];
    let mut has_sent = false;

    while !stop_signals.manager_stop_signal.load(Ordering::SeqCst) {
        // Collect new key presses
        while let Ok(time) = rx.try_recv() {
            key_times.push(time);
        }

        // Remove old key presses
        let now = Instant::now();
        key_times.retain(|&t| now.duration_since(t) < window_duration);

        // Calculate WPM and smooth transitions so typing bursts warm up quickly without jitter
        let keys = key_times.len() as f32;
        let raw_wpm = (keys / 5.0) / (window_duration.as_secs_f32() / 60.0);
        smoothed_wpm = smoothed_wpm * 0.75 + raw_wpm * 0.25;
        manager.telemetry.wpm_tenths.store((smoothed_wpm.clamp(0.0, 999.0) * 10.0) as u16, Ordering::Relaxed);

        let color = get_wpm_color(smoothed_wpm);

        let mut final_arr: [u8; 12] = [0; 12];
        for i in 0..4 {
            final_arr[i * 3] = color[0];
            final_arr[i * 3 + 1] = color[1];
            final_arr[i * 3 + 2] = color[2];
        }

        // Apply brightness
        let brightness_mult = match profile.brightness {
            crate::enums::Brightness::Low => 0.5,
            crate::enums::Brightness::High => 1.0,
        };

        for byte in &mut final_arr {
            *byte = (*byte as f32 * brightness_mult) as u8;
        }

        if !has_sent || final_arr != last_sent {
            if let Err(err) = manager.keyboard.set_colors_to(&final_arr) {
                eprintln!("WPM HID error: {err}");
                break;
            }
            last_sent = final_arr;
            has_sent = true;
        }

        thread::sleep(Duration::from_millis(100));
    }

    kill_thread.store(true, Ordering::SeqCst);
}

fn get_wpm_color(wpm: f32) -> [u8; 3] {
    let capped_wpm = wpm.clamp(0.0, 75.0);

    if capped_wpm < 25.0 {
        // Blue [0, 80, 255] -> Purple [180, 0, 255]
        let factor = capped_wpm / 25.0;
        [(180.0 * factor) as u8, (80.0 * (1.0 - factor)) as u8, 255]
    } else if capped_wpm < 55.0 {
        // Purple [180, 0, 255] -> Orange [255, 130, 0]
        let factor = (capped_wpm - 25.0) / 30.0;
        [(180.0 + 75.0 * factor) as u8, (130.0 * factor) as u8, (255.0 * (1.0 - factor)) as u8]
    } else {
        // Orange [255, 130, 0] -> Burning Red [255, 0, 0]
        let factor = (capped_wpm - 55.0) / 20.0;
        [255, (130.0 * (1.0 - factor)) as u8, 0]
    }
}
