use eframe::{
    egui::{
        style::{Selection, WidgetVisuals, Widgets},
        CornerRadius, Frame, Margin, Visuals,
    },
    epaint::{Color32, Stroke, Vec2},
};

pub const BG_CANVAS: Color32 = Color32::from_rgb(18, 19, 22); // #121316
pub const BG_SURFACE: Color32 = Color32::from_rgb(28, 30, 36); // #1C1E24
pub const BG_SURFACE_ALT: Color32 = Color32::from_rgb(36, 39, 48); // #242730
pub const BG_EXTREME: Color32 = Color32::from_rgb(12, 13, 16);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(46, 50, 62);
pub const ACCENT_LEGION: Color32 = Color32::from_rgb(0, 168, 232); // #00A8E8
pub const ACCENT_SELECTION: Color32 = Color32::from_rgb(0, 120, 172);
pub const ACCENT_SOFT: Color32 = Color32::from_rgba_premultiplied(0, 22, 31, 34);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(236, 240, 246);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(148, 156, 172);
pub const WARNING_AMBER: Color32 = Color32::from_rgb(255, 190, 80);

pub struct Theme {
    pub spacing: SpacingStyle,
    pub visuals: Visuals,
}

impl Default for Theme {
    fn default() -> Self {
        let mut visuals = Visuals::dark();
        visuals.panel_fill = BG_CANVAS;
        visuals.window_fill = BG_SURFACE;
        visuals.faint_bg_color = Color32::from_rgb(22, 24, 29);
        visuals.extreme_bg_color = BG_EXTREME;
        visuals.window_corner_radius = CornerRadius::same(10);
        visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
        visuals.selection = Selection {
            bg_fill: ACCENT_SELECTION,
            stroke: Stroke::new(1.0_f32, ACCENT_LEGION),
        };
        visuals.widgets = legion_widgets();

        Self {
            spacing: SpacingStyle::default(),
            visuals,
        }
    }
}

impl Theme {
    pub fn card_frame(&self) -> Frame {
        Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
    }
}

fn legion_widgets() -> Widgets {
    let radius = CornerRadius::same(6);
    Widgets {
        noninteractive: WidgetVisuals {
            bg_fill: BG_SURFACE,
            weak_bg_fill: BG_SURFACE,
            bg_stroke: Stroke::new(1.0_f32, BORDER_SUBTLE),
            corner_radius: radius,
            fg_stroke: Stroke::new(1.0_f32, TEXT_PRIMARY),
            expansion: 0.0,
        },
        inactive: WidgetVisuals {
            bg_fill: BG_SURFACE_ALT,
            weak_bg_fill: Color32::from_rgb(32, 35, 43),
            bg_stroke: Stroke::new(1.0_f32, Color32::from_rgb(56, 61, 74)),
            corner_radius: radius,
            fg_stroke: Stroke::new(1.0_f32, TEXT_PRIMARY),
            expansion: 0.0,
        },
        hovered: WidgetVisuals {
            bg_fill: Color32::from_rgb(46, 51, 63),
            weak_bg_fill: Color32::from_rgb(42, 46, 57),
            bg_stroke: Stroke::new(1.0_f32, ACCENT_LEGION),
            corner_radius: radius,
            fg_stroke: Stroke::new(1.5_f32, Color32::WHITE),
            expansion: 1.0,
        },
        active: WidgetVisuals {
            bg_fill: ACCENT_SELECTION,
            weak_bg_fill: ACCENT_SELECTION,
            bg_stroke: Stroke::new(1.5_f32, ACCENT_LEGION),
            corner_radius: radius,
            fg_stroke: Stroke::new(1.5_f32, Color32::WHITE),
            expansion: 1.0,
        },
        open: WidgetVisuals {
            bg_fill: BG_SURFACE_ALT,
            weak_bg_fill: BG_SURFACE_ALT,
            bg_stroke: Stroke::new(1.0_f32, ACCENT_LEGION),
            corner_radius: radius,
            fg_stroke: Stroke::new(1.0_f32, Color32::WHITE),
            expansion: 0.0,
        },
    }
}

pub struct SpacingStyle {
    pub default: Vec2,
    pub large: f32,
    pub medium: f32,
}

impl Default for SpacingStyle {
    fn default() -> Self {
        Self {
            default: Vec2::new(8.0, 6.0),
            large: 14.0,
            medium: 8.0,
        }
    }
}
