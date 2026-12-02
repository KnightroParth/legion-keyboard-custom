//! Drawing of the 15ARH7 keyboard, coloured by the four hardware RGB zones.
//!
//! Key positions follow the 15" IdeaPad Gaming 3 layout (main block + numpad).
//! The controller lights whole zones, never single keys, so every key simply
//! takes the colour of the zone it belongs to.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

/// (width in key units, unused). A width of 0 marks the gap before the numpad.
type Row = &'static [(f32, u8)];

const ROWS: [(f32, Row); 6] = [
    // Function row (shorter keys)
    (
        0.7,
        &[
            (1.0, 0),
            (1.0, 0),
            (1.0, 0),
            (1.0, 0),
            (1.0, 0),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 2),
            (1.0, 2),
            (1.0, 2),
            (1.0, 2),
            (1.0, 2),
            (1.0, 3),
            (1.0, 3),
            (1.0, 3),
            (1.0, 3),
        ],
    ),
    // ` 1 2 ... = Backspace | NumLk / * -
    (
        1.0,
        &[
            (1.0, 0),
            (1.0, 0),
            (1.0, 0),
            (1.0, 0),
            (1.0, 0),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 2),
            (1.0, 2),
            (1.0, 2),
            (2.0, 2),
            (0.0, 0),
            (1.0, 3),
            (1.0, 3),
            (1.0, 3),
            (1.0, 3),
        ],
    ),
    // Tab Q ... \ | 7 8 9 +
    (
        1.0,
        &[
            (1.5, 0),
            (1.0, 0),
            (1.0, 0),
            (1.0, 0),
            (1.0, 0),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 2),
            (1.0, 2),
            (1.0, 2),
            (1.5, 2),
            (0.0, 0),
            (1.0, 3),
            (1.0, 3),
            (1.0, 3),
            (1.0, 3),
        ],
    ),
    // Caps A ... ' Enter | 4 5 6
    (
        1.0,
        &[
            (1.75, 0),
            (1.0, 0),
            (1.0, 0),
            (1.0, 0),
            (1.0, 0),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 2),
            (1.0, 2),
            (2.25, 2),
            (0.0, 0),
            (1.0, 3),
            (1.0, 3),
            (1.0, 3),
            (1.0, 3),
        ],
    ),
    // Shift Z ... / Shift Up | 1 2 3 Enter
    (
        1.0,
        &[
            (2.25, 0),
            (1.0, 0),
            (1.0, 0),
            (1.0, 0),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 1),
            (1.0, 2),
            (1.0, 2),
            (1.75, 2),
            (1.0, 2),
            (0.0, 0),
            (1.0, 3),
            (1.0, 3),
            (1.0, 3),
            (1.0, 3),
        ],
    ),
    // Ctrl Fn Win Alt Space Alt Ctrl ← ↓ → | 0 .
    (
        1.0,
        &[
            (1.25, 0),
            (1.0, 0),
            (1.0, 0),
            (1.25, 0),
            (5.0, 1),
            (1.0, 2),
            (1.0, 2),
            (1.0, 2),
            (1.0, 2),
            (1.0, 2),
            (0.0, 0),
            (2.0, 3),
            (1.0, 3),
            (1.0, 3),
        ],
    ),
];

const TOTAL_UNITS: f32 = 19.5;
const GAP: f32 = 0.12;

pub const ZONE_NAMES: [&str; 4] = ["Zone 1 · left", "Zone 2 · centre-left", "Zone 3 · centre-right", "Zone 4 · numpad"];

pub fn to_color(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

/// Draws the keyboard and returns the zone the user clicked, if any.
pub fn show(ui: &mut Ui, colors: &[u8; 12], selected_zone: Option<usize>, interactive: bool) -> Option<usize> {
    let width = ui.available_width();
    let unit = width / TOTAL_UNITS;
    let height: f32 = ROWS.iter().map(|(h, _)| h * unit).sum::<f32>() + unit * 0.2;
    let sense = if interactive { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), sense);
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(14, 15, 19));

    let zone_color = |z: usize| to_color([colors[z * 3], colors[z * 3 + 1], colors[z * 3 + 2]]);
    let mut clicked = None;
    let pointer = response.interact_pointer_pos();
    let hover = response.hover_pos();

    let mut y = rect.top() + unit * 0.1;
    for (row_height, keys) in ROWS {
        let mut x = rect.left() + unit * 0.1;
        for &(w, _) in keys {
            if w == 0.0 {
                // gap between main block and numpad
                x += unit * 0.5;
                continue;
            }
            let key = Rect::from_min_size(Pos2::new(x + unit * GAP / 2.0, y + unit * GAP / 2.0), Vec2::new(w * unit - unit * GAP, row_height * unit - unit * GAP));
            let center_units = (x - rect.left()) / unit + w / 2.0;
            let zone = zone_for_column(center_units);
            let fill = zone_color(zone);
            let lit = fill.r() as u16 + fill.g() as u16 + fill.b() as u16 > 0;
            let fill = if lit { fill } else { Color32::from_rgb(30, 32, 38) };
            let is_selected = selected_zone == Some(zone);
            let hovered = interactive && hover.is_some_and(|p| key.contains(p));
            let stroke = if is_selected {
                Stroke::new(1.5_f32, Color32::WHITE)
            } else if hovered {
                Stroke::new(1.0_f32, Color32::from_gray(200))
            } else {
                Stroke::new(0.5_f32, Color32::from_gray(60))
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
        response.on_hover_text("Click a key to select (or paint) its zone. The hardware lights whole zones, not single keys.");
    }
    clicked
}

/// Approximate zone boundaries in key units: the main block (15u) splits in three,
/// the numpad/nav cluster is zone 4.
fn zone_for_column(center_units: f32) -> usize {
    if center_units > 15.3 {
        3
    } else if center_units > 10.1 {
        2
    } else if center_units > 5.1 {
        1
    } else {
        0
    }
}

/// Four small swatches, used in lists.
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

#[allow(dead_code)]
pub fn zone_label(ui: &mut egui::Ui, zone: usize) {
    ui.label(ZONE_NAMES[zone]);
}
