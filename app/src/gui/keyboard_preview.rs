//! Drawing of the 4-zone Lenovo Legion / LOQ keyboard silhouette.
//!
//! Includes the full numpad and signature lowered offset arrow cluster.
//! The hardware controller lights whole zones, never single keys, so every key
//! renders the colour of the zone it belongs to.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use super::style::{ACCENT_LEGION, BG_EXTREME, BORDER_SUBTLE};

#[derive(Clone, Copy)]
enum KeyItem {
    Key { w: f32, y_offset: f32 },
    Gap(f32),
}

const fn k(w: f32) -> KeyItem {
    KeyItem::Key { w, y_offset: 0.0 }
}

const fn offset_k(w: f32, y_offset: f32) -> KeyItem {
    KeyItem::Key { w, y_offset }
}

const fn gap(w: f32) -> KeyItem {
    KeyItem::Gap(w)
}

const ROWS: [(f32, &[KeyItem]); 6] = [
    // Function row (15u main + 1.4u gap + 4u numpad header)
    (
        0.72,
        &[
            k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0),
            gap(1.4),
            k(1.0), k(1.0), k(1.0), k(1.0),
        ],
    ),
    // ` 1 2 ... = Backspace | NumLk / * -
    (
        1.0,
        &[
            k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(2.0),
            gap(1.4),
            k(1.0), k(1.0), k(1.0), k(1.0),
        ],
    ),
    // Tab Q ... \ | 7 8 9 +
    (
        1.0,
        &[
            k(1.5), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.5),
            gap(1.4),
            k(1.0), k(1.0), k(1.0), k(1.0),
        ],
    ),
    // Caps A ... ' Enter | 4 5 6 +
    (
        1.0,
        &[
            k(1.75), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(2.25),
            gap(1.4),
            k(1.0), k(1.0), k(1.0), k(1.0),
        ],
    ),
    // LShift Z ... / RShift ↑ | 1 2 3 Enter
    (
        1.0,
        &[
            k(2.25), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.0), k(1.75), offset_k(1.0, 0.20),
            gap(1.4),
            k(1.0), k(1.0), k(1.0), k(1.0),
        ],
    ),
    // Ctrl Fn Win Alt Space Alt Ctrl ← ↓ → | 0 . Enter
    (
        1.0,
        &[
            k(1.25), k(1.0), k(1.0), k(1.25), k(6.5), k(1.0), k(1.0),
            offset_k(1.0, 0.20), offset_k(1.0, 0.20), offset_k(1.0, 0.20),
            gap(0.4),
            k(2.0), k(1.0), k(1.0),
        ],
    ),
];

const TOTAL_UNITS: f32 = 21.0;
const GAP: f32 = 0.13;

pub const ZONE_NAMES: [&str; 4] = ["Zone 1 · Left", "Zone 2 · Center-L", "Zone 3 · Center-R", "Zone 4 · Numpad"];

pub fn to_color(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

/// Draws the 4-zone keyboard hero and returns the zone the user clicked, if any.
pub fn show(ui: &mut Ui, colors: &[u8; 12], selected_zone: Option<usize>, interactive: bool) -> Option<usize> {
    let width = ui.available_width();
    let unit = (width / TOTAL_UNITS).min(34.0);
    let draw_width = unit * TOTAL_UNITS;
    let height: f32 = ROWS.iter().map(|(h, _)| h * unit).sum::<f32>() + unit * 0.65;
    let sense = if interactive { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), sense);
    let painter = ui.painter_at(rect);

    // Center chassis horizontally if width exceeded our max key unit scale
    let chassis = Rect::from_min_size(Pos2::new(rect.center().x - draw_width / 2.0, rect.top()), Vec2::new(draw_width, height));
    painter.rect(chassis, CornerRadius::same(8), BG_EXTREME, Stroke::new(1.0_f32, BORDER_SUBTLE), StrokeKind::Inside);

    let zone_color = |z: usize| to_color([colors[z * 3], colors[z * 3 + 1], colors[z * 3 + 2]]);
    let mut clicked = None;
    let pointer = response.interact_pointer_pos();
    let hover = response.hover_pos();

    let mut y = chassis.top() + unit * 0.22;
    for (row_height, keys) in ROWS {
        let mut x = chassis.left() + unit * 0.30;
        for &item in keys {
            let (w, y_offset) = match item {
                KeyItem::Gap(w) => {
                    x += w * unit;
                    continue;
                }
                KeyItem::Key { w, y_offset } => (w, y_offset),
            };

            let key = Rect::from_min_size(
                Pos2::new(x + unit * GAP / 2.0, y + (y_offset + GAP / 2.0) * unit),
                Vec2::new(w * unit - unit * GAP, row_height * unit - unit * GAP),
            );
            let center_units = (x - chassis.left()) / unit + w / 2.0;
            let zone = zone_for_column(center_units);
            let raw = zone_color(zone);
            let luma = u16::from(raw.r()) + u16::from(raw.g()) + u16::from(raw.b());
            let lit = luma > 18;
            let fill = if lit { raw } else { Color32::from_rgb(31, 34, 42) };

            if lit {
                let glow = Color32::from_rgba_unmultiplied(raw.r(), raw.g(), raw.b(), 32);
                painter.rect_filled(key.expand(2.0), CornerRadius::same(4), glow);
            }

            let is_selected = selected_zone == Some(zone);
            let hovered = interactive && hover.is_some_and(|p| key.contains(p));
            let stroke = if is_selected {
                Stroke::new(1.5_f32, ACCENT_LEGION)
            } else if hovered {
                Stroke::new(1.2_f32, Color32::WHITE)
            } else if lit {
                Stroke::new(0.6_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 55))
            } else {
                Stroke::new(0.6_f32, Color32::from_rgb(56, 60, 72))
            };

            painter.rect(key, CornerRadius::same(3), fill, stroke, StrokeKind::Inside);

            if pointer.is_some_and(|p| key.contains(p)) && response.clicked() {
                clicked = Some(zone);
            }
            x += w * unit;
        }
        y += row_height * unit;
    }

    if interactive {
        response.on_hover_text("Click any key cluster to select its hardware RGB zone.");
    }
    clicked
}

/// Approximate zone boundaries in key units across the 21u Legion layout:
/// main block splits into 3 zones, arrow cluster falls in zone 3, numpad is zone 4.
fn zone_for_column(center_units: f32) -> usize {
    if center_units > 16.4 {
        3
    } else if center_units > 10.4 {
        2
    } else if center_units > 5.4 {
        1
    } else {
        0
    }
}

/// Four small swatches, used in profile lists and slot rows.
pub fn swatches(ui: &mut Ui, colors: &[u8; 12], size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(size * 4.0 + 6.0, size), Sense::hover());
    for z in 0..4 {
        let r = Rect::from_min_size(Pos2::new(rect.left() + z as f32 * (size + 2.0), rect.top()), Vec2::splat(size));
        ui.painter().rect(
            r,
            CornerRadius::same(2),
            to_color([colors[z * 3], colors[z * 3 + 1], colors[z * 3 + 2]]),
            Stroke::new(0.5_f32, Color32::from_gray(80)),
            StrokeKind::Inside,
        );
    }
}

/// Smooth 4-segment gradient thumbnail strip for animated preset cards.
pub fn gradient_strip(ui: &mut Ui, colors: &[u8; 12], height: f32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(4), BG_EXTREME);

    let seg_w = (rect.width() - 6.0).max(4.0) / 4.0;
    for z in 0..4 {
        let seg = Rect::from_min_size(Pos2::new(rect.left() + z as f32 * (seg_w + 2.0), rect.top()), Vec2::new(seg_w, rect.height()));
        let col = to_color([colors[z * 3], colors[z * 3 + 1], colors[z * 3 + 2]]);
        painter.rect_filled(seg, CornerRadius::same(3), col);
    }
}

#[allow(dead_code)]
pub fn zone_label(ui: &mut egui::Ui, zone: usize) {
    ui.label(ZONE_NAMES[zone]);
}
