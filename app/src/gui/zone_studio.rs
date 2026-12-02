//! Zone Animation Studio: frame-by-frame editor for the four hardware RGB zones.

use std::time::Instant;

use eframe::egui::{self, Color32, ComboBox, RichText, ScrollArea, Slider, Ui};

use crate::{
    enums::Brightness,
    hotkey_slots::{SlotTarget, SLOT_COUNT},
    manager::zone_animation::{ZoneAnimation, ZoneFrame, MAX_FRAME_MS, MIN_FRAME_MS},
};

use super::keyboard_preview::{self, ZONE_NAMES};

const HISTORY_LIMIT: usize = 100;

pub enum StudioAction {
    /// Play this animation on the keyboard now (does not save it).
    Apply(ZoneAnimation),
    /// Animations or slot references changed; persist settings.
    Persist,
}

pub struct ZoneStudio {
    /// Name of the saved animation being edited (None = new, unsaved).
    editing: Option<String>,
    draft: ZoneAnimation,
    frame: usize,
    zone: Option<usize>,
    paint_mode: bool,
    brush: [u8; 3],
    undo: Vec<(ZoneAnimation, usize)>,
    redo: Vec<(ZoneAnimation, usize)>,
    last_edit: Option<(usize, usize)>,
    preview_started: Option<Instant>,
    dirty: bool,
}

impl Default for ZoneStudio {
    fn default() -> Self {
        Self {
            editing: None,
            draft: template_chase("New animation".into()),
            frame: 0,
            zone: Some(0),
            paint_mode: false,
            brush: [0, 220, 255],
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            preview_started: None,
            dirty: false,
        }
    }
}

fn unique_name(base: &str, animations: &[ZoneAnimation]) -> String {
    if !animations.iter().any(|a| a.name == base) {
        return base.to_string();
    }
    (2..).map(|n| format!("{base} {n}")).find(|n| !animations.iter().any(|a| &a.name == n)).unwrap()
}

fn template_chase(name: String) -> ZoneAnimation {
    let color = [0, 220, 255];
    let frames = (0..4)
        .map(|lit| {
            let mut zones = [[0; 3]; 4];
            zones[lit] = color;
            ZoneFrame { zones, duration_ms: 250, fade: false }
        })
        .collect();
    ZoneAnimation {
        name,
        frames,
        looping: true,
        brightness: Brightness::High,
    }
}

fn template_build_up(name: String) -> ZoneAnimation {
    let color = [255, 40, 200];
    let mut frames: Vec<ZoneFrame> = (0..=4)
        .map(|n| {
            let mut zones = [[0; 3]; 4];
            for z in zones.iter_mut().take(n) {
                *z = color;
            }
            ZoneFrame { zones, duration_ms: 300, fade: false }
        })
        .collect();
    frames.last_mut().unwrap().duration_ms = 800;
    ZoneAnimation {
        name,
        frames,
        looping: true,
        brightness: Brightness::High,
    }
}

fn template_pulse(name: String) -> ZoneAnimation {
    let frames = vec![
        ZoneFrame {
            zones: [[120, 0, 255]; 4],
            duration_ms: 900,
            fade: true,
        },
        ZoneFrame {
            zones: [[10, 0, 30]; 4],
            duration_ms: 900,
            fade: true,
        },
    ];
    ZoneAnimation {
        name,
        frames,
        looping: true,
        brightness: Brightness::High,
    }
}

impl ZoneStudio {
    pub fn open(&mut self, animation: &ZoneAnimation) {
        self.editing = Some(animation.name.clone());
        self.draft = animation.clone();
        self.frame = 0;
        self.undo.clear();
        self.redo.clear();
        self.last_edit = None;
        self.dirty = false;
        self.preview_started = None;
    }

    fn snapshot(&mut self, edit_key: Option<(usize, usize)>) {
        // Consecutive edits of the same control (e.g. dragging one colour picker) form one undo step.
        if edit_key.is_some() && edit_key == self.last_edit {
            return;
        }
        self.last_edit = edit_key;
        self.undo.push((self.draft.clone(), self.frame));
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }

    fn undo(&mut self) {
        if let Some((anim, frame)) = self.undo.pop() {
            self.redo.push((std::mem::replace(&mut self.draft, anim), self.frame));
            self.frame = frame.min(self.draft.frames.len().saturating_sub(1));
            self.last_edit = None;
            self.dirty = true;
        }
    }

    fn redo(&mut self) {
        if let Some((anim, frame)) = self.redo.pop() {
            self.undo.push((std::mem::replace(&mut self.draft, anim), self.frame));
            self.frame = frame.min(self.draft.frames.len().saturating_sub(1));
            self.last_edit = None;
            self.dirty = true;
        }
    }

    fn new_from(&mut self, anim: ZoneAnimation) {
        self.editing = None;
        self.draft = anim;
        self.frame = 0;
        self.undo.clear();
        self.redo.clear();
        self.last_edit = None;
        self.dirty = true;
        self.preview_started = None;
    }

    /// Commit the draft into the saved list, keeping slot references in sync on rename.
    fn save(&mut self, animations: &mut Vec<ZoneAnimation>, slots: &mut [SlotTarget; SLOT_COUNT]) -> Result<(), String> {
        let name = self.draft.name.trim().to_string();
        if name.is_empty() {
            return Err("Give the animation a name first.".into());
        }
        if self.draft.frames.is_empty() {
            return Err("An animation needs at least one frame.".into());
        }
        let clash = animations.iter().any(|a| a.name == name && Some(&a.name) != self.editing.as_ref());
        if clash {
            return Err(format!("An animation called '{name}' already exists."));
        }
        self.draft.name = name.clone();
        match self.editing.as_ref().and_then(|old| animations.iter().position(|a| &a.name == old)) {
            Some(i) => {
                let old = std::mem::replace(&mut animations[i], self.draft.clone()).name;
                if old != name {
                    for slot in slots.iter_mut() {
                        if *slot == SlotTarget::Animation(old.clone()) {
                            *slot = SlotTarget::Animation(name.clone());
                        }
                    }
                }
            }
            None => animations.push(self.draft.clone()),
        }
        self.editing = Some(name);
        self.dirty = false;
        Ok(())
    }

    pub fn show(&mut self, ui: &mut Ui, animations: &mut Vec<ZoneAnimation>, slots: &mut [SlotTarget; SLOT_COUNT], toasts: &mut egui_notify::Toasts) -> Option<StudioAction> {
        let mut action = None;

        // ── Library row ─────────────────────────────────────────────
        ui.horizontal(|ui| {
            let current = self.editing.clone().unwrap_or_else(|| "(unsaved)".into());
            ComboBox::from_id_salt("studio-open").selected_text(format!("Open: {current}")).width(200.0).show_ui(ui, |ui| {
                if animations.is_empty() {
                    ui.label("No saved animations yet");
                }
                for anim in animations.iter() {
                    if ui.selectable_label(self.editing.as_deref() == Some(&anim.name), &anim.name).clicked() {
                        self.open(anim);
                    }
                }
            });
            ui.menu_button("New...", |ui| {
                let base = unique_name("New animation", animations);
                if ui.button("Chase (one zone at a time)").clicked() {
                    self.new_from(template_chase(base.clone()));
                    ui.close_menu();
                }
                if ui.button("Build-up (left to right)").clicked() {
                    self.new_from(template_build_up(base.clone()));
                    ui.close_menu();
                }
                if ui.button("Pulse (fade)").clicked() {
                    self.new_from(template_pulse(base.clone()));
                    ui.close_menu();
                }
                if ui.button("Blank").clicked() {
                    self.new_from(ZoneAnimation::new(base));
                    ui.close_menu();
                }
            });
            if ui.add_enabled(self.editing.is_some(), egui::Button::new("Duplicate")).clicked() {
                let mut copy = self.draft.clone();
                copy.name = unique_name(&format!("{} copy", copy.name), animations);
                self.new_from(copy);
            }
            if let Some(name) = self.editing.clone() {
                if ui.button("Delete").on_hover_text("Delete this saved animation. Slots that used it become empty.").clicked() {
                    animations.retain(|a| a.name != name);
                    for slot in slots.iter_mut() {
                        if *slot == SlotTarget::Animation(name.clone()) {
                            *slot = SlotTarget::Empty;
                        }
                    }
                    self.new_from(template_chase(unique_name("New animation", animations)));
                    self.dirty = false;
                    action = Some(StudioAction::Persist);
                    toasts.info(format!("Deleted '{name}'"));
                }
            }
        });

        ui.horizontal(|ui| {
            ui.label("Name");
            if ui.add(egui::TextEdit::singleline(&mut self.draft.name).desired_width(170.0)).changed() {
                self.dirty = true;
            }
            let mut looping = self.draft.looping;
            if ui.checkbox(&mut looping, "Loop").changed() {
                self.snapshot(None);
                self.draft.looping = looping;
            }
            ui.label("Brightness");
            for b in [Brightness::Low, Brightness::High] {
                if ui.selectable_label(self.draft.brightness == b, b.to_string()).clicked() && self.draft.brightness != b {
                    self.snapshot(None);
                    self.draft.brightness = b;
                }
            }
            if self.dirty {
                ui.label(RichText::new("● unsaved").color(Color32::from_rgb(255, 190, 80)));
            }
        });

        // ── Keyboard preview ────────────────────────────────────────
        self.frame = self.frame.min(self.draft.frames.len().saturating_sub(1));
        let colors = match self.preview_started {
            Some(start) => {
                let (colors, wait) = self.draft.sample(start.elapsed().as_millis() as u64);
                match wait {
                    Some(ms) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(ms)),
                    None => self.preview_started = None,
                }
                colors
            }
            None => self.draft.frames.get(self.frame).map(ZoneFrame::rgb_array).unwrap_or([0; 12]),
        };
        let selected = if self.preview_started.is_some() { None } else { self.zone };
        if let Some(z) = keyboard_preview::show(ui, &colors, selected, self.preview_started.is_none()) {
            if self.paint_mode && !self.draft.frames.is_empty() {
                self.snapshot(None);
                self.draft.frames[self.frame].zones[z] = self.brush;
            }
            self.zone = Some(z);
        }

        // ── Frame strip ─────────────────────────────────────────────
        ui.horizontal(|ui| {
            ui.label(RichText::new("Frames").strong());
            if ui.button("➕ Add").on_hover_text("Add a blank frame after the selected one").clicked() {
                self.snapshot(None);
                let at = (self.frame + 1).min(self.draft.frames.len());
                self.draft.frames.insert(at, ZoneFrame::default());
                self.frame = at;
            }
            if ui.add_enabled(!self.draft.frames.is_empty(), egui::Button::new("Duplicate frame")).clicked() {
                self.snapshot(None);
                let copy = self.draft.frames[self.frame];
                self.draft.frames.insert(self.frame + 1, copy);
                self.frame += 1;
            }
            if ui.add_enabled(self.draft.frames.len() > 1, egui::Button::new("🗑 Delete")).clicked() {
                self.snapshot(None);
                self.draft.frames.remove(self.frame);
                self.frame = self.frame.min(self.draft.frames.len() - 1);
            }
            if ui.add_enabled(self.frame > 0, egui::Button::new("◀")).on_hover_text("Move frame earlier").clicked() {
                self.snapshot(None);
                self.draft.frames.swap(self.frame, self.frame - 1);
                self.frame -= 1;
            }
            if ui
                .add_enabled(self.frame + 1 < self.draft.frames.len(), egui::Button::new("▶"))
                .on_hover_text("Move frame later")
                .clicked()
            {
                self.snapshot(None);
                self.draft.frames.swap(self.frame, self.frame + 1);
                self.frame += 1;
            }
            ui.separator();
            if ui.add_enabled(!self.undo.is_empty(), egui::Button::new("Undo")).clicked() {
                self.undo();
            }
            if ui.add_enabled(!self.redo.is_empty(), egui::Button::new("Redo")).clicked() {
                self.redo();
            }
        });
        ScrollArea::horizontal().id_salt("frame-strip").max_height(46.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                for (i, frame) in self.draft.frames.iter().enumerate() {
                    let resp = ui
                        .scope(|ui| {
                            ui.vertical(|ui| {
                                keyboard_preview::swatches(ui, &frame.rgb_array(), 12.0);
                                let fade = if frame.fade { " fade" } else { "" };
                                ui.selectable_label(i == self.frame && self.preview_started.is_none(), format!("#{} {}ms{fade}", i + 1, frame.duration_ms))
                            })
                            .inner
                        })
                        .inner;
                    if resp.clicked() {
                        self.frame = i;
                        self.preview_started = None;
                    }
                }
            });
        });

        // ── Selected frame editor ───────────────────────────────────
        if let Some(frame) = self.draft.frames.get(self.frame).copied() {
            let mut edited = frame;
            let mut edit_key = None;
            ui.horizontal(|ui| {
                for z in 0..4 {
                    ui.vertical(|ui| {
                        ui.small(ZONE_NAMES[z]);
                        if ui.color_edit_button_srgb(&mut edited.zones[z]).changed() {
                            edit_key = Some((self.frame, z));
                        }
                    });
                }
            });
            ui.horizontal(|ui| {
                ui.label("Duration");
                if ui.add(Slider::new(&mut edited.duration_ms, MIN_FRAME_MS..=MAX_FRAME_MS).logarithmic(true).suffix(" ms")).changed() {
                    edit_key = Some((self.frame, 10));
                }
                if ui.checkbox(&mut edited.fade, "Fade to next").changed() {
                    edit_key = Some((self.frame, 11));
                }
            });
            ui.horizontal(|ui| {
                ui.toggle_value(&mut self.paint_mode, "Paint mode")
                    .on_hover_text("When on, clicking a key fills its zone with the brush colour");
                ui.color_edit_button_srgb(&mut self.brush);
                if ui.button("Fill all zones").clicked() {
                    edited.zones = [self.brush; 4];
                    edit_key = Some((self.frame, 20));
                }
                if ui.button("Clear frame").clicked() {
                    edited.zones = [[0; 3]; 4];
                    edit_key = Some((self.frame, 21));
                }
                if let (Some(z), false) = (self.zone, self.paint_mode) {
                    if ui.button(format!("Brush to zone {}", z + 1)).clicked() {
                        edited.zones[z] = self.brush;
                        edit_key = Some((self.frame, 30 + z));
                    }
                }
            });
            if edited != frame {
                self.snapshot(edit_key);
                self.draft.frames[self.frame] = edited;
            }
        }

        // ── Preview / Save / Apply / Assign ─────────────────────────
        ui.separator();
        ui.horizontal(|ui| {
            let previewing = self.preview_started.is_some();
            if ui.button(if previewing { "⏹ Stop preview" } else { "▶ Preview" }).on_hover_text("Play on screen only").clicked() {
                self.preview_started = if previewing { None } else { Some(Instant::now()) };
            }
            if ui.button("💾 Save").on_hover_text("Save to your animation library").clicked() {
                match self.save(animations, slots) {
                    Ok(()) => {
                        toasts.success(format!("Saved '{}'", self.draft.name));
                        action = Some(StudioAction::Persist);
                    }
                    Err(e) => {
                        toasts.error(e);
                    }
                }
            }
            if ui.button("⌨ Apply to keyboard").on_hover_text("Play on the physical keyboard now").clicked() {
                action = Some(StudioAction::Apply(self.draft.clone()));
            }
            ui.separator();
            ui.label("Assign to slot");
            for i in 0..SLOT_COUNT {
                let assigned = self.editing.as_ref().is_some_and(|n| slots[i] == SlotTarget::Animation(n.clone()));
                let resp = ui
                    .selectable_label(assigned, format!("{}", i + 1))
                    .on_hover_text(format!("Slot {} currently: {}", i + 1, slots[i].label()));
                if resp.clicked() {
                    match self.save(animations, slots) {
                        Ok(()) => {
                            slots[i] = SlotTarget::Animation(self.draft.name.clone());
                            toasts.success(format!("'{}' saved and assigned to slot {}", self.draft.name, i + 1));
                            action = Some(StudioAction::Persist);
                        }
                        Err(e) => {
                            toasts.error(e);
                        }
                    }
                }
            }
        });

        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_rename_updates_slot_references() {
        let mut studio = ZoneStudio::default();
        let mut anims = Vec::new();
        let mut slots = [SlotTarget::Empty, SlotTarget::Empty, SlotTarget::Empty, SlotTarget::Empty];
        studio.draft.name = "Circuit".into();
        studio.save(&mut anims, &mut slots).unwrap();
        slots[1] = SlotTarget::Animation("Circuit".into());
        studio.draft.name = "Circuit v2".into();
        studio.save(&mut anims, &mut slots).unwrap();
        assert_eq!(anims.len(), 1);
        assert_eq!(slots[1], SlotTarget::Animation("Circuit v2".into()));
    }

    #[test]
    fn save_rejects_duplicate_names() {
        let mut studio = ZoneStudio::default();
        let mut anims = vec![template_pulse("Pulse".into())];
        let mut slots = Default::default();
        studio.draft.name = "Pulse".into();
        assert!(studio.save(&mut anims, &mut slots).is_err());
    }

    #[test]
    fn undo_redo_round_trip() {
        let mut studio = ZoneStudio::default();
        let original = studio.draft.clone();
        studio.snapshot(None);
        studio.draft.frames.clear();
        studio.undo();
        assert_eq!(studio.draft, original);
        studio.redo();
        assert!(studio.draft.frames.is_empty());
    }
}
