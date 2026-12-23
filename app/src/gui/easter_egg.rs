use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, Context, CornerRadius, Painter, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2,
};

const VERSION_CLICKS_TO_UNLOCK: u8 = 5;
const CLICK_SEQUENCE_TIMEOUT: Duration = Duration::from_secs(2);
const STAGE_SIZE: Vec2 = Vec2::new(468.0, 214.0);

pub(super) struct EasterEgg {
    version_clicks: u8,
    last_version_click: Option<Instant>,
    started_at: Option<Instant>,
    sprites: Option<Result<SpriteSheets, String>>,
}

impl EasterEgg {
    pub(super) fn new() -> Self {
        Self {
            version_clicks: 0,
            last_version_click: None,
            started_at: None,
            sprites: None,
        }
    }

    pub(super) fn register_version_click(&mut self) {
        self.register_version_click_at(Instant::now());
    }

    fn register_version_click_at(&mut self, now: Instant) {
        if self.last_version_click.map_or(true, |last| now.duration_since(last) > CLICK_SEQUENCE_TIMEOUT) {
            self.version_clicks = 0;
        }

        self.version_clicks += 1;
        self.last_version_click = Some(now);
        if self.version_clicks >= VERSION_CLICKS_TO_UNLOCK {
            self.version_clicks = 0;
            self.last_version_click = None;
            self.started_at = Some(now);
        }
    }

    pub(super) fn show(&mut self, ctx: &Context) {
        let Some(started_at) = self.started_at else {
            return;
        };

        let sprites = self.sprites.get_or_insert_with(|| SpriteSheets::load(ctx));
        let elapsed = started_at.elapsed().as_secs_f32();
        ctx.request_repaint_after(Duration::from_millis(80));

        let mut open = true;
        let mut close = false;
        egui::Window::new("A secret encounter")
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(520.0, 376.0))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("A SECRET ENCOUNTER").size(22.0).strong().color(Color32::from_rgb(255, 213, 112)));
                    ui.add_space(8.0);

                    let (stage, _) = ui.allocate_exact_size(STAGE_SIZE, Sense::hover());
                    match sprites {
                        Ok(sprites) => draw_stage(ui.painter(), stage, sprites, elapsed),
                        Err(error) => {
                            ui.painter().rect_filled(stage, CornerRadius::same(8), Color32::from_rgb(22, 27, 41));
                            ui.painter().text(
                                stage.center(),
                                Align2::CENTER_CENTER,
                                format!("Knight sprites could not be loaded: {error}"),
                                egui::FontId::proportional(14.0),
                                Color32::LIGHT_RED,
                            );
                        }
                    }

                    ui.add_space(8.0);
                    ui.label(RichText::new("THE RGB REALM IS SAFE... FOR NOW").small().strong().color(Color32::from_rgb(127, 205, 185)));
                    ui.add_space(6.0);
                    if ui.button("Return to Legion RGB").clicked() {
                        close = true;
                    }
                });
            });

        if !open || close {
            self.started_at = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_version_clicks_unlock_the_animation() {
        let mut easter_egg = EasterEgg::new();
        let start = Instant::now();

        for click in 0..4 {
            easter_egg.register_version_click_at(start + Duration::from_millis(click));
        }
        assert!(easter_egg.started_at.is_none());

        easter_egg.register_version_click_at(start + Duration::from_millis(4));
        assert!(easter_egg.started_at.is_some());
    }

    #[test]
    fn version_click_sequence_restarts_after_timeout() {
        let mut easter_egg = EasterEgg::new();
        let start = Instant::now();

        for click in 0..4 {
            easter_egg.register_version_click_at(start + Duration::from_millis(click));
        }
        for click in 0..4 {
            easter_egg.register_version_click_at(start + Duration::from_secs(3) + Duration::from_millis(click));
        }
        assert!(easter_egg.started_at.is_none());

        easter_egg.register_version_click_at(start + Duration::from_secs(3) + Duration::from_millis(4));
        assert!(easter_egg.started_at.is_some());
    }
}

struct SpriteSheet {
    texture: TextureHandle,
    frame_width: u32,
    frame_height: u32,
    frame_count: usize,
}

impl SpriteSheet {
    fn load(ctx: &Context, name: &str, bytes: &[u8], frame_width: u32) -> Result<Self, String> {
        let image = image::load_from_memory(bytes).map_err(|error| format!("Could not decode {name}: {error}"))?.to_rgba8();
        let width = image.width();
        let height = image.height();
        if frame_width == 0 || width % frame_width != 0 || width / frame_width == 0 {
            return Err(format!("Invalid frame layout for {name}"));
        }

        let frame_count = (width / frame_width) as usize;
        let texture = ctx.load_texture(
            name,
            egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], image.as_raw()),
            TextureOptions::NEAREST,
        );

        Ok(Self {
            texture,
            frame_width,
            frame_height: height,
            frame_count,
        })
    }

    fn paint_frame(&self, painter: &Painter, rect: Rect, frame: usize) {
        let frame = frame % self.frame_count;
        let u_start = frame as f32 / self.frame_count as f32;
        let u_end = (frame + 1) as f32 / self.frame_count as f32;
        painter.image(
            self.texture.id(),
            rect,
            Rect::from_min_max(Pos2::new(u_start, 0.0), Pos2::new(u_end, 1.0)),
            Color32::WHITE,
        );
    }
}

struct SpriteSheets {
    idle: SpriteSheet,
    run: SpriteSheet,
    attack_one: SpriteSheet,
    attack_two: SpriteSheet,
}

impl SpriteSheets {
    fn load(ctx: &Context) -> Result<Self, String> {
        Ok(Self {
            idle: SpriteSheet::load(ctx, "easter-egg-knight-idle", include_bytes!("../../res/easter_egg/idle.png"), 128)?,
            run: SpriteSheet::load(ctx, "easter-egg-knight-run", include_bytes!("../../res/easter_egg/run.png"), 128)?,
            attack_one: SpriteSheet::load(ctx, "easter-egg-knight-attack-one", include_bytes!("../../res/easter_egg/attack_1.png"), 128)?,
            attack_two: SpriteSheet::load(ctx, "easter-egg-knight-attack-two", include_bytes!("../../res/easter_egg/attack_2.png"), 128)?,
        })
    }
}

fn draw_stage(painter: &Painter, rect: Rect, sprites: &SpriteSheets, elapsed: f32) {
    painter.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(19, 25, 42));
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0, Color32::from_rgb(62, 75, 102)),
        StrokeKind::Inside,
    );

    for (x, y, size) in [
        (0.10, 0.18, 3.0),
        (0.27, 0.29, 2.0),
        (0.43, 0.13, 2.0),
        (0.64, 0.22, 3.0),
        (0.82, 0.15, 2.0),
        (0.91, 0.37, 2.0),
    ] {
        let center = Pos2::new(rect.left() + rect.width() * x, rect.top() + rect.height() * y);
        painter.rect_filled(Rect::from_center_size(center, Vec2::splat(size)), CornerRadius::same(0), Color32::from_rgb(210, 224, 255));
    }

    let ground_y = rect.bottom() - 23.0;
    painter.rect_filled(
        Rect::from_min_max(Pos2::new(rect.left(), ground_y), rect.right_bottom()),
        CornerRadius::same(0),
        Color32::from_rgb(35, 48, 55),
    );
    painter.line_segment(
        [Pos2::new(rect.left(), ground_y), Pos2::new(rect.right(), ground_y)],
        Stroke::new(2.0, Color32::from_rgb(92, 154, 119)),
    );

    let run_duration = 1.25;
    let first_attack_duration = 0.65;
    let second_attack_duration = 0.55;
    let cycle_duration = 4.35;
    let cycle_time = elapsed % cycle_duration;
    let (sheet, frame, x, attacking) = if cycle_time < run_duration {
        let progress = cycle_time / run_duration;
        (
            &sprites.run,
            (cycle_time * 10.0) as usize,
            rect.left() + 30.0 + progress * rect.width() * 0.34,
            false,
        )
    } else if cycle_time < run_duration + first_attack_duration {
        let attack_time = cycle_time - run_duration;
        (
            &sprites.attack_one,
            (attack_time * 10.0) as usize,
            rect.left() + rect.width() * 0.38,
            true,
        )
    } else if cycle_time < run_duration + first_attack_duration + second_attack_duration {
        let attack_time = cycle_time - run_duration - first_attack_duration;
        (
            &sprites.attack_two,
            (attack_time * 10.0) as usize,
            rect.left() + rect.width() * 0.38,
            true,
        )
    } else {
        let idle_time = cycle_time - run_duration - first_attack_duration - second_attack_duration;
        (
            &sprites.idle,
            (idle_time * 5.0) as usize,
            rect.left() + rect.width() * 0.38,
            false,
        )
    };

    let size = Vec2::new(sheet.frame_width as f32 * 1.5, sheet.frame_height as f32 * 1.5);
    let sprite_rect = Rect::from_min_size(Pos2::new(x, ground_y - size.y), size);
    sheet.paint_frame(painter, sprite_rect, frame);

    if attacking {
        let slash_center = Pos2::new(sprite_rect.right() + 20.0, sprite_rect.top() + 49.0);
        painter.line_segment(
            [slash_center + Vec2::new(-14.0, 12.0), slash_center + Vec2::new(14.0, -12.0)],
            Stroke::new(4.0, Color32::from_rgb(255, 225, 135)),
        );
        painter.text(
            slash_center + Vec2::new(12.0, -22.0),
            Align2::CENTER_CENTER,
            "POW!",
            egui::FontId::proportional(16.0),
            Color32::from_rgb(255, 213, 112),
        );
    }
}
