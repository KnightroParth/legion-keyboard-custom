//! Small translucent on-screen popup, like the Caps Lock or volume indicator, shown when a
//! shortcut changes the slot or the brightness.
//!
//! GNOME refuses `org.gnome.Shell.ShowOSD` to other programs, so this draws its own window:
//! override-redirect (never takes focus), 32-bit ARGB (translucent under the compositor),
//! an empty input shape (clicks pass through), bottom centre of the monitor with the pointer.
//! It fades out on its own after a moment.

use std::{
    ffi::CString,
    mem,
    os::raw::{c_char, c_int, c_uint, c_ulong},
    ptr,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

use ab_glyph::{point, Font, FontArc, PxScale, ScaleFont};
use x11::{xfixes, xinerama, xlib};

use crate::{
    battery::PowerEvent,
    hotkey_service::KeyboardBrightness,
    hotkey_slots::{SlotTarget, SLOT_COUNT},
    persist::Settings,
};

const WIDTH: usize = 320;
const HEIGHT: usize = 112;
const RADIUS: f32 = 18.0;
const SHOW_FOR: Duration = Duration::from_millis(1400);
const FADE_FOR: Duration = Duration::from_millis(250);
const TICK: Duration = Duration::from_millis(16);
const SHAPE_INPUT: c_int = 2;

#[derive(Clone, Debug, PartialEq)]
pub enum Indicator {
    /// Position in the cycle: `Some(slot)` or `None` for RGB Off.
    Slot(Option<usize>),
    /// Brightness level 1..=3.
    Brightness(usize),
    /// Battery percentage, drawn as one bar.
    Battery(u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct OsdContent {
    pub title: String,
    pub subtitle: String,
    pub indicator: Indicator,
    pub accent: [u8; 3],
}

impl OsdContent {
    /// What the popup says after a Super + Space press.
    pub fn for_cycle(settings: &Settings) -> Self {
        match settings.hotkey_cycle_index.filter(|_| !settings.lighting_off) {
            Some(i) if i < SLOT_COUNT => {
                let target = &settings.hotkey_slots[i];
                Self {
                    title: target.label().to_string(),
                    subtitle: format!("Slot {} of {SLOT_COUNT}", i + 1),
                    indicator: Indicator::Slot(Some(i)),
                    accent: slot_accent(settings, target),
                }
            }
            _ => Self {
                title: "RGB Off".into(),
                subtitle: "Keyboard backlight".into(),
                indicator: Indicator::Slot(None),
                accent: [150, 150, 160],
            },
        }
    }

    /// What the popup says after a Super + Shift + Space press.
    pub fn for_brightness(settings: &Settings) -> Self {
        let level = match settings.keyboard_brightness {
            KeyboardBrightness::Dim => 1,
            KeyboardBrightness::Medium => 2,
            KeyboardBrightness::Full => 3,
        };
        Self {
            title: format!("Brightness: {}", settings.keyboard_brightness.label()),
            subtitle: format!("Level {level} of 3"),
            indicator: Indicator::Brightness(level),
            accent: [255, 214, 110],
        }
    }
}

impl OsdContent {
    /// What the popup says when the charger or battery state changes.
    pub fn for_power(event: &PowerEvent) -> Self {
        let (title, state, accent) = match *event {
            PowerEvent::Plugged(s) => ("Charging", s, [0, 230, 110]),
            PowerEvent::Unplugged(s) => ("On battery", s, [235, 235, 245]),
            PowerEvent::Low(s, level) => ("Battery low", s, if level <= 10 { [255, 60, 60] } else { [255, 150, 40] }),
        };
        let mode = match (state.limit, matches!(event, PowerEvent::Plugged(_))) {
            (Some(100), true) => " · charging to 100%".to_string(),
            (Some(limit), true) => format!(" · stops at {limit}%"),
            _ => String::new(),
        };
        Self {
            title: title.into(),
            subtitle: format!("{}%{mode}", state.percent),
            indicator: Indicator::Battery(state.percent),
            accent,
        }
    }
}

/// The most vivid zone colour of the slot's item, so the popup matches the keyboard.
fn slot_accent(settings: &Settings, target: &SlotTarget) -> [u8; 3] {
    let colours = match target {
        SlotTarget::Profile(n) => settings.profiles.iter().find(|p| p.name.as_deref() == Some(n.as_str())).map(|p| p.rgb_array()),
        SlotTarget::Animation(n) => settings.zone_animations.iter().find(|a| &a.name == n).and_then(|a| a.frames.first()).map(|f| f.rgb_array()),
        SlotTarget::Empty => None,
    };
    colours
        .and_then(|c| {
            c.chunks(3)
                .map(|z| [z[0], z[1], z[2]])
                .max_by_key(|z| {
                    let (max, min) = (*z.iter().max().unwrap() as u32, *z.iter().min().unwrap() as u32);
                    (max - min) * 2 + max
                })
                .filter(|z| z.iter().any(|&v| v > 40))
        })
        .unwrap_or([235, 235, 245])
}

/// Handle to the popup thread. Cheap to keep; showing never blocks the caller.
pub struct Osd {
    tx: Sender<OsdContent>,
}

impl Osd {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel();
        let _ = thread::Builder::new().name("legion-osd".into()).spawn(move || run(rx));
        Self { tx }
    }

    pub fn show(&self, content: OsdContent) {
        let _ = self.tx.send(content);
    }
}

fn run(rx: Receiver<OsdContent>) {
    let fonts = Fonts::load();
    let mut window: Option<Window> = None;
    let mut open_error_logged = false;
    // What is on screen and since when.
    let mut current: Option<(OsdContent, Instant)> = None;

    loop {
        let message = if current.is_some() {
            match rx.recv_timeout(TICK) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            }
        };

        if let Some(mut content) = message {
            // Several quick presses: show only the latest.
            while let Ok(newer) = rx.try_recv() {
                content = newer;
            }
            if window.is_none() {
                match Window::open() {
                    Ok(w) => window = Some(w),
                    Err(e) => {
                        if !open_error_logged {
                            eprintln!("Legion RGB: on-screen popup unavailable: {e}");
                            open_error_logged = true;
                        }
                        continue;
                    }
                }
            }
            let w = window.as_mut().unwrap();
            w.render(&fonts, &content);
            w.show();
            current = Some((content, Instant::now()));
            continue;
        }

        if let (Some((_, since)), Some(w)) = (&current, window.as_mut()) {
            let age = since.elapsed();
            if age >= SHOW_FOR + FADE_FOR {
                w.hide();
                current = None;
            } else if age > SHOW_FOR {
                w.put(1.0 - (age - SHOW_FOR).as_secs_f32() / FADE_FOR.as_secs_f32());
            } else {
                w.handle_events();
            }
        }
    }
}

struct Fonts {
    title: FontArc,
    body: FontArc,
}

impl Fonts {
    fn load() -> Self {
        let fallback = || FontArc::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).expect("embedded font");
        let system = |files: &[&str]| {
            files
                .iter()
                .find_map(|f| std::fs::read(format!("/usr/share/fonts/truetype/ubuntu/{f}")).ok().and_then(|b| FontArc::try_from_vec(b).ok()))
        };
        Self {
            title: system(&["Ubuntu-M.ttf", "Ubuntu-R.ttf"]).unwrap_or_else(fallback),
            body: system(&["Ubuntu-R.ttf"]).unwrap_or_else(fallback),
        }
    }
}

struct Window {
    display: *mut xlib::Display,
    root: c_ulong,
    window: c_ulong,
    gc: xlib::GC,
    visual: *mut xlib::Visual,
    /// Premultiplied ARGB, fully opaque version of the popup.
    frame: Vec<u32>,
    /// Scratch buffer for the faded copy sent to the server.
    out: Vec<u32>,
    alpha: f32,
    mapped: bool,
}

impl Window {
    fn open() -> Result<Self, String> {
        unsafe {
            let display = xlib::XOpenDisplay(ptr::null());
            if display.is_null() {
                return Err("could not open the X11 display".into());
            }
            let screen = xlib::XDefaultScreen(display);
            let root = xlib::XRootWindow(display, screen);
            let mut vinfo: xlib::XVisualInfo = mem::zeroed();
            if xlib::XMatchVisualInfo(display, screen, 32, xlib::TrueColor, &mut vinfo) == 0 {
                xlib::XCloseDisplay(display);
                return Err("no 32-bit (transparent) visual".into());
            }
            let mut attrs: xlib::XSetWindowAttributes = mem::zeroed();
            attrs.colormap = xlib::XCreateColormap(display, root, vinfo.visual, xlib::AllocNone);
            attrs.border_pixel = 0;
            attrs.background_pixel = 0;
            attrs.override_redirect = xlib::True;
            attrs.event_mask = xlib::ExposureMask;
            let window = xlib::XCreateWindow(
                display,
                root,
                0,
                0,
                WIDTH as c_uint,
                HEIGHT as c_uint,
                0,
                32,
                xlib::InputOutput as c_uint,
                vinfo.visual,
                xlib::CWColormap | xlib::CWBorderPixel | xlib::CWBackPixel | xlib::CWOverrideRedirect | xlib::CWEventMask,
                &mut attrs,
            );

            let name = CString::new("Legion RGB").unwrap();
            xlib::XStoreName(display, window, name.as_ptr());
            let atom = |n: &str| {
                let n = CString::new(n).unwrap();
                xlib::XInternAtom(display, n.as_ptr(), xlib::False)
            };
            let kind = atom("_NET_WM_WINDOW_TYPE_NOTIFICATION");
            xlib::XChangeProperty(
                display,
                window,
                atom("_NET_WM_WINDOW_TYPE"),
                xlib::XA_ATOM,
                32,
                xlib::PropModeReplace,
                &kind as *const c_ulong as *const u8,
                1,
            );

            // Empty input shape: clicks go to whatever is underneath.
            let region = xfixes::XFixesCreateRegion(display, ptr::null_mut(), 0);
            xfixes::XFixesSetWindowShapeRegion(display, window, SHAPE_INPUT, 0, 0, region);
            xfixes::XFixesDestroyRegion(display, region);

            let gc = xlib::XCreateGC(display, window, 0, ptr::null_mut());
            Ok(Self {
                display,
                root,
                window,
                gc,
                visual: vinfo.visual,
                frame: vec![0; WIDTH * HEIGHT],
                out: vec![0; WIDTH * HEIGHT],
                alpha: 1.0,
                mapped: false,
            })
        }
    }

    /// Bottom centre of the monitor the pointer is on.
    fn place(&self) {
        unsafe {
            let (mut px, mut py, mut wx, mut wy, mut mask) = (0, 0, 0, 0, 0);
            let (mut root_ret, mut child) = (0, 0);
            xlib::XQueryPointer(self.display, self.root, &mut root_ret, &mut child, &mut px, &mut py, &mut wx, &mut wy, &mut mask);

            let screen = xlib::XDefaultScreen(self.display);
            let mut area = (0, 0, xlib::XDisplayWidth(self.display, screen), xlib::XDisplayHeight(self.display, screen));
            let mut count = 0;
            let screens = xinerama::XineramaQueryScreens(self.display, &mut count);
            if !screens.is_null() {
                for s in std::slice::from_raw_parts(screens, count.max(0) as usize) {
                    let (x, y, w, h) = (s.x_org as c_int, s.y_org as c_int, s.width as c_int, s.height as c_int);
                    if px >= x && px < x + w && py >= y && py < y + h {
                        area = (x, y, w, h);
                    }
                }
                xlib::XFree(screens.cast());
            }
            let (x, y, w, h) = area;
            xlib::XMoveWindow(self.display, self.window, x + (w - WIDTH as c_int) / 2, y + h - HEIGHT as c_int - h / 7);
        }
    }

    fn show(&mut self) {
        self.place();
        unsafe {
            if self.mapped {
                xlib::XRaiseWindow(self.display, self.window);
            } else {
                xlib::XMapRaised(self.display, self.window);
                self.mapped = true;
            }
        }
        self.put(1.0);
    }

    fn hide(&mut self) {
        if self.mapped {
            unsafe {
                xlib::XUnmapWindow(self.display, self.window);
                xlib::XFlush(self.display);
            }
            self.mapped = false;
        }
    }

    /// Redraw after the compositor asks (e.g. right after mapping).
    fn handle_events(&mut self) {
        let mut exposed = false;
        unsafe {
            while xlib::XPending(self.display) > 0 {
                let mut event: xlib::XEvent = mem::zeroed();
                xlib::XNextEvent(self.display, &mut event);
                exposed |= event.get_type() == xlib::Expose;
            }
        }
        if exposed {
            self.put(self.alpha);
        }
    }

    /// Send the frame to the server at the given opacity.
    fn put(&mut self, alpha: f32) {
        self.alpha = alpha.clamp(0.0, 1.0);
        let scale = (self.alpha * 256.0) as u32;
        for (o, &p) in self.out.iter_mut().zip(&self.frame) {
            *o = if scale >= 256 {
                p
            } else {
                let ch = |shift: u32| (((p >> shift) & 0xff) * scale >> 8) << shift;
                ch(24) | ch(16) | ch(8) | ch(0)
            };
        }
        unsafe {
            let image = xlib::XCreateImage(
                self.display,
                self.visual,
                32,
                xlib::ZPixmap,
                0,
                self.out.as_mut_ptr() as *mut c_char,
                WIDTH as c_uint,
                HEIGHT as c_uint,
                32,
                0,
            );
            if image.is_null() {
                return;
            }
            xlib::XPutImage(self.display, self.window, self.gc, image, 0, 0, 0, 0, WIDTH as c_uint, HEIGHT as c_uint);
            // The pixels belong to `self.out`; only free the XImage header.
            (*image).data = ptr::null_mut();
            xlib::XDestroyImage(image);
            xlib::XFlush(self.display);
        }
    }

    fn render(&mut self, fonts: &Fonts, content: &OsdContent) {
        let canvas = &mut Canvas(&mut self.frame);
        canvas.0.fill(0);
        canvas.rounded_rect(0.0, 0.0, WIDTH as f32, HEIGHT as f32, RADIUS, [18, 18, 26], 0.82);
        canvas.rounded_rect_outline(0.5, 0.5, WIDTH as f32 - 1.0, HEIGHT as f32 - 1.0, RADIUS, [255, 255, 255], 0.10);

        // Title with a colour dot, centred; shrink long names to fit.
        let max_text = WIDTH as f32 - 64.0;
        let mut size = 24.0;
        while size > 15.0 && text_width(&fonts.title, size, &content.title) > max_text {
            size -= 1.0;
        }
        let dot = 12.0;
        let title_w = text_width(&fonts.title, size, &content.title).min(max_text);
        let start = (WIDTH as f32 - (dot + 10.0 + title_w)) / 2.0;
        canvas.rounded_rect(start, 31.0, dot, dot, dot / 2.0, content.accent, 1.0);
        canvas.text(&fonts.title, size, &content.title, start + dot + 10.0, 45.0, [255, 255, 255], 1.0, max_text);

        let sub_w = text_width(&fonts.body, 14.0, &content.subtitle);
        canvas.text(&fonts.body, 14.0, &content.subtitle, (WIDTH as f32 - sub_w) / 2.0, 68.0, [210, 210, 222], 0.85, max_text);

        if let Indicator::Battery(percent) = content.indicator {
            let (bar_w, bar_h) = (212.0, 8.0);
            let x = (WIDTH as f32 - bar_w) / 2.0;
            canvas.rounded_rect(x, 84.0, bar_w, bar_h, bar_h / 2.0, [255, 255, 255], 0.20);
            let fill = (bar_w * f32::from(percent.min(100)) / 100.0).max(bar_h);
            canvas.rounded_rect(x, 84.0, fill, bar_h, bar_h / 2.0, content.accent, 1.0);
            return;
        }

        // Indicator pills.
        let (count, active): (usize, Box<dyn Fn(usize) -> bool>) = match content.indicator {
            Indicator::Slot(current) => {
                let on = current.unwrap_or(SLOT_COUNT);
                (SLOT_COUNT + 1, Box::new(move |i| i == on))
            }
            Indicator::Brightness(level) => (3, Box::new(move |i| i < level)),
            Indicator::Battery(_) => unreachable!("drawn above"),
        };
        let (pill_w, pill_h, gap) = (if count > 3 { 36.0 } else { 56.0 }, 8.0, 8.0);
        let total = count as f32 * pill_w + (count - 1) as f32 * gap;
        let mut x = (WIDTH as f32 - total) / 2.0;
        for i in 0..count {
            if active(i) {
                canvas.rounded_rect(x, 84.0, pill_w, pill_h, pill_h / 2.0, content.accent, 1.0);
            } else {
                canvas.rounded_rect(x, 84.0, pill_w, pill_h, pill_h / 2.0, [255, 255, 255], 0.20);
            }
            x += pill_w + gap;
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            xlib::XFreeGC(self.display, self.gc);
            xlib::XDestroyWindow(self.display, self.window);
            xlib::XCloseDisplay(self.display);
        }
    }
}

fn text_width(font: &FontArc, size: f32, text: &str) -> f32 {
    let font = font.as_scaled(PxScale::from(size));
    let mut width = 0.0;
    let mut previous = None;
    for c in text.chars() {
        let id = font.glyph_id(c);
        if let Some(p) = previous {
            width += font.kern(p, id);
        }
        width += font.h_advance(id);
        previous = Some(id);
    }
    width
}

/// Premultiplied ARGB software canvas of WIDTH × HEIGHT.
struct Canvas<'a>(&'a mut [u32]);

impl Canvas<'_> {
    fn blend(&mut self, x: i32, y: i32, rgb: [u8; 3], alpha: f32) {
        if x < 0 || y < 0 || x >= WIDTH as i32 || y >= HEIGHT as i32 || alpha <= 0.0 {
            return;
        }
        let a = alpha.min(1.0);
        let px = &mut self.0[y as usize * WIDTH + x as usize];
        let dst = |shift: u32| ((*px >> shift) & 0xff) as f32;
        let mix = |src: f32, d: f32| ((src * a + d * (1.0 - a)).round().clamp(0.0, 255.0)) as u32;
        *px = mix(255.0, dst(24)) << 24 | mix(rgb[0] as f32, dst(16)) << 16 | mix(rgb[1] as f32, dst(8)) << 8 | mix(rgb[2] as f32, dst(0));
    }

    /// Signed distance from (px, py) to a rounded rectangle; negative inside.
    fn rrect_distance(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let qx = (px - cx).abs() - (w / 2.0 - r);
        let qy = (py - cy).abs() - (h / 2.0 - r);
        (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r
    }

    fn rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, rgb: [u8; 3], alpha: f32) {
        for py in (y.floor() as i32)..=((y + h).ceil() as i32) {
            for px in (x.floor() as i32)..=((x + w).ceil() as i32) {
                let d = Self::rrect_distance(px as f32 + 0.5, py as f32 + 0.5, x, y, w, h, r);
                self.blend(px, py, rgb, alpha * (0.5 - d).clamp(0.0, 1.0));
            }
        }
    }

    fn rounded_rect_outline(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, rgb: [u8; 3], alpha: f32) {
        for py in (y.floor() as i32)..=((y + h).ceil() as i32) {
            for px in (x.floor() as i32)..=((x + w).ceil() as i32) {
                let d = Self::rrect_distance(px as f32 + 0.5, py as f32 + 0.5, x, y, w, h, r);
                self.blend(px, py, rgb, alpha * (1.0 - d.abs()).clamp(0.0, 1.0));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, font: &FontArc, size: f32, text: &str, x: f32, baseline: f32, rgb: [u8; 3], alpha: f32, max_width: f32) {
        let scale = PxScale::from(size);
        let scaled = font.as_scaled(scale);
        let mut caret = x;
        let mut previous = None;
        for c in text.chars() {
            let id = scaled.glyph_id(c);
            if let Some(p) = previous {
                caret += scaled.kern(p, id);
            }
            if caret + scaled.h_advance(id) > x + max_width {
                break;
            }
            if let Some(outline) = font.outline_glyph(id.with_scale_and_position(scale, point(caret, baseline))) {
                let bounds = outline.px_bounds();
                outline.draw(|gx, gy, coverage| {
                    self.blend(bounds.min.x as i32 + gx as i32, bounds.min.y as i32 + gy as i32, rgb, alpha * coverage);
                });
            }
            caret += scaled.h_advance(id);
            previous = Some(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manager::profile::Profile;

    #[test]
    fn content_for_slots_off_and_brightness() {
        let mut s = Settings::default();
        s.profiles.push(Profile {
            name: Some("Neon".into()),
            ..Profile::default()
        });
        s.hotkey_slots[0] = SlotTarget::Profile("Neon".into());
        s.hotkey_cycle_index = Some(0);
        let c = OsdContent::for_cycle(&s);
        assert_eq!((c.title.as_str(), c.subtitle.as_str(), c.indicator), ("Neon", "Slot 1 of 4", Indicator::Slot(Some(0))));

        s.lighting_off = true;
        assert_eq!(OsdContent::for_cycle(&s).title, "RGB Off");

        s.keyboard_brightness = KeyboardBrightness::Medium;
        let b = OsdContent::for_brightness(&s);
        assert_eq!((b.title.as_str(), b.indicator), ("Brightness: Medium", Indicator::Brightness(2)));
    }

    #[test]
    fn render_draws_inside_the_rounded_panel_only() {
        let mut frame = vec![0u32; WIDTH * HEIGHT];
        Canvas(&mut frame).rounded_rect(0.0, 0.0, WIDTH as f32, HEIGHT as f32, RADIUS, [18, 18, 26], 0.82);
        assert_eq!(frame[0] >> 24, 0, "corner stays transparent");
        assert!(frame[(HEIGHT / 2) * WIDTH + WIDTH / 2] >> 24 > 200, "centre is filled");
    }
}
