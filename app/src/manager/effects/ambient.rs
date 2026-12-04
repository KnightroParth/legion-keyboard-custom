use std::{
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

use fast_image_resize as fr;

use fr::{ResizeOptions, Resizer};
use scrap::{Capturer, Display, Frame, TraitCapturer, TraitPixelBuffer};

use crate::manager::Inner;

#[derive(Clone, Copy)]
struct ScreenDimensions {
    src: (u32, u32),
    dest: (u32, u32),
}

const AMBIENT_FPS: u8 = 60;
const AMBIENT_SATURATION_BOOST: f32 = 1.0;

pub fn play(manager: &mut Inner) {
    while !manager.stop_signals.manager_stop_signal.load(Ordering::SeqCst) {
        let Ok(mut displays) = Display::all() else {
            thread::sleep(Duration::from_millis(500));
            continue;
        };
        if displays.is_empty() {
            thread::sleep(Duration::from_millis(500));
            continue;
        }
        let display = displays.remove(0);

        let Ok(mut capturer) = Capturer::new(display) else {
            thread::sleep(Duration::from_millis(500));
            continue;
        };

        let dimensions = ScreenDimensions {
            src: (capturer.width() as u32, capturer.height() as u32),
            dest: (4, 1),
        };

        let seconds_per_frame = Duration::from_nanos(1_000_000_000 / u64::from(AMBIENT_FPS));
        let mut resizer = fr::Resizer::new();
        let resize_options = ResizeOptions::new().use_alpha(false);
        let mut dst_image = fr::images::Image::new(dimensions.dest.0, dimensions.dest.1, fr::PixelType::U8x4);
        let mut last_rgb = [0u8; 12];
        let mut has_sent = false;

        while !manager.stop_signals.keyboard_stop_signal.load(Ordering::SeqCst) {
            let now = Instant::now();

            match capturer.frame(seconds_per_frame) {
                Ok(frame) => {
                    if let Some(rgb) = process_frame(frame, dimensions, &mut resizer, &mut dst_image, &resize_options) {
                        if !has_sent || rgb != last_rgb {
                            if let Err(err) = manager.keyboard.set_colors_to(&rgb) {
                                eprintln!("AmbientLight HID error: {err}");
                                return;
                            }
                            last_rgb = rgb;
                            has_sent = true;
                        }
                    }
                }
                Err(error) => match error.kind() {
                    // WouldBlock in DXGI simply means the screen content hasn't changed;
                    // do not switch to GDI (GDI capture causes cursor flicker and DWM stutter).
                    std::io::ErrorKind::WouldBlock => {}
                    _ => {
                        #[cfg(windows)]
                        if !capturer.is_gdi() {
                            capturer.set_gdi();
                            continue;
                        }
                        break;
                    }
                },
            }

            let elapsed_time = now.elapsed();
            if elapsed_time < seconds_per_frame {
                thread::sleep(seconds_per_frame - elapsed_time);
            }
        }
    }
}

fn process_frame(
    frame: Frame,
    dimensions: ScreenDimensions,
    resizer: &mut Resizer,
    dst_image: &mut fr::images::Image<'static>,
    resize_options: &ResizeOptions,
) -> Option<[u8; 12]> {
    let Frame::PixelBuffer(buf) = frame else {
        unreachable!("Attempted to extract vec from Texture variant in the Ambient effect");
    };

    let data = buf.data();
    let expected_len = (dimensions.src.0 as usize) * (dimensions.src.1 as usize) * 4;
    if data.len() < expected_len {
        return None;
    }

    let src_image = fr::images::ImageRef::new(dimensions.src.0, dimensions.src.1, &data[..expected_len], fr::PixelType::U8x4).ok()?;
    resizer.resize(&src_image, dst_image, Some(resize_options)).ok()?;

    let bgr_arr = dst_image.buffer();

    // BGRA -> RGBA and force alpha to 255 on only the 4 resized zone pixels
    // so photon_rs saturation math handles white/gray screens accurately.
    let mut rgba: [u8; 16] = [0; 16];
    for (src, dst) in bgr_arr.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = 255;
    }

    let mut img = photon_rs::PhotonImage::new(rgba.to_vec(), 4, 1);
    photon_rs::colour_spaces::saturate_hsv(&mut img, AMBIENT_SATURATION_BOOST);

    // RGBA -> RGB
    let raw = img.get_raw_pixels();
    let mut rgb: [u8; 12] = [0; 12];
    for (src, dst) in raw.chunks_exact(4).zip(rgb.chunks_exact_mut(3)) {
        dst[0] = src[0];
        dst[1] = src[1];
        dst[2] = src[2];
    }

    Some(rgb)
}
