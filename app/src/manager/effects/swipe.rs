use std::{sync::atomic::Ordering, thread, time::Duration};

use crate::{
    enums::{Direction, SwipeMode},
    manager::{profile::Profile, Inner},
};

pub fn play(manager: &mut Inner, profile: &Profile, mode: SwipeMode, clean_with_black: bool) {
    let mut change_rgb_array = profile.rgb_array();
    let fill_rgb_array = profile.rgb_array();
    let mut used_colors_array: [u8; 12] = [0; 12];

    let speed = profile.speed.max(1);
    let change_steps = (40 / speed).max(6);
    let fill_steps = (20 / speed).max(4);

    while !manager.stop_signals.manager_stop_signal.load(Ordering::SeqCst) {
        match mode {
            SwipeMode::Change => {
                match profile.direction {
                    Direction::Left => change_rgb_array.rotate_right(3),
                    Direction::Right => change_rgb_array.rotate_left(3),
                }
                if let Err(err) = manager.keyboard.transition_colors_to(&change_rgb_array, change_steps, 25) {
                    eprintln!("Swipe HID error: {err}");
                    break;
                }
            }
            SwipeMode::Fill => {
                let range: [usize; 4] = match profile.direction {
                    Direction::Left => [0, 1, 2, 3],
                    Direction::Right => [3, 2, 1, 0],
                };

                for i in range {
                    for j in range {
                        if manager.stop_signals.manager_stop_signal.load(Ordering::SeqCst) {
                            return;
                        }
                        used_colors_array[j * 3] = fill_rgb_array[i * 3];
                        used_colors_array[j * 3 + 1] = fill_rgb_array[i * 3 + 1];
                        used_colors_array[j * 3 + 2] = fill_rgb_array[i * 3 + 2];
                        if let Err(err) = manager.keyboard.transition_colors_to(&used_colors_array, fill_steps, 15) {
                            eprintln!("Swipe HID error: {err}");
                            return;
                        }
                    }
                    if clean_with_black {
                        for j in range {
                            if manager.stop_signals.manager_stop_signal.load(Ordering::SeqCst) {
                                return;
                            }
                            used_colors_array[j * 3] = 0;
                            used_colors_array[j * 3 + 1] = 0;
                            used_colors_array[j * 3 + 2] = 0;
                            if let Err(err) = manager.keyboard.transition_colors_to(&used_colors_array, fill_steps, 15) {
                                eprintln!("Swipe HID error: {err}");
                                return;
                            }
                        }
                    }
                }
            }
        }

        thread::sleep(Duration::from_millis(20));
    }
}
