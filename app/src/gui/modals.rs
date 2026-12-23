use eframe::egui::{Color32, Context, Frame, ScrollArea};
use egui_modal::{Modal, ModalStyle};

pub fn unique_instance(ctx: &Context) -> bool {
    let mut exit_app = false;

    let modal = Modal::new(ctx, "unique_instance_error_modal");

    modal.show(|ui| {
        modal.title(ui, "Warning");
        modal.frame(ui, |ui| {
            modal.body(ui, "Another instance is already running, please close it and try again.");
        });

        modal.buttons(ui, |ui| {
            exit_app = modal.caution_button(ui, "Exit").clicked();
        });
    });

    modal.open();

    exit_app
}

pub fn manager_error(ctx: &Context) -> bool {
    let mut exit_app = false;

    let modal = Modal::new(ctx, "manager_error_modal");

    modal.show(|ui| {
        modal.title(ui, "Warning");
        modal.frame(ui, |ui| {
            modal.body(ui, "Failed to find a valid keyboard. Ensure that you have a supported model and that the application has access to it.");
            // Try to match the modal's overall margin
            #[cfg(target_os = "linux")]
            ui.vertical(|ui| {
                Frame::NONE.inner_margin(ModalStyle::default().body_margin).show(ui, |ui| {
                    ui.colored_label(Color32::from_hex("#ff9900").unwrap(), "On Linux, you may need to configure additional permissions:");
                    let url = "https://github.com/KnightroParth/legion-keyboard-custom/blob/main/docs/Fedora-Guide.md#keyboard-permissions-udev-rules";
                    if ui.link(url).clicked() {
                        let _ = open::that(url);
                    }
                });
            });

            modal.body(ui, "In certain cases, this may be due to a driver or hardware error.");

            if let Ok(list) = legion_rgb_driver::find_possible_keyboards() {
                if list.iter().any(|d| d.eq_ignore_ascii_case("0x048d:0xc101")) {
                    ui.colored_label(
                        Color32::from_hex("#ff9900").unwrap(),
                        "Detected ITE controller in fallback/safe mode (0x048d:0xc101). Try an EC reset (unplug AC, shut down, and hold the power button for 60s).",
                    );
                }
                if !list.is_empty() {
                    modal.body(ui, "A list of possible keyboards was found, please attach it when making an issue:");
                }
                Frame::new().fill(Color32::from_gray(20)).inner_margin(5.0).corner_radius(6.0).show(ui, |ui| {
                    ScrollArea::vertical().show(ui, |ui| {
                        if list.is_empty() {
                            ui.label("No candidates found");
                        } else {
                            for d in list {
                                ui.label(d);
                            }
                        }
                    });
                });
            }
        });

        modal.buttons(ui, |ui| {
            exit_app = modal.caution_button(ui, "Exit").clicked();
        });
    });

    modal.open();

    exit_app
}

pub fn about(ctx: &Context, easter_egg: &mut super::easter_egg::EasterEgg) -> Modal {
    let modal = Modal::new(ctx, "about_modal");

    modal.show(|ui| {
        modal.title(ui, "About");
        modal.frame(ui, |ui| {
            modal.body(ui, "Maintained by KnightroParth (originally by 4JX).");
            // Try to match the modal's overall margin
            ui.vertical(|ui| {
                Frame::NONE.inner_margin(ModalStyle::default().body_margin).show(ui, |ui| {
                    ui.label("Enjoying the app? Leave a star or check for updates:");
                    let repo_url = "https://github.com/KnightroParth/legion-keyboard-custom";
                    if ui.link(repo_url).clicked() {
                        let _ = open::that(repo_url);
                    }

                    ui.add_space(4.0);
                    ui.label("Something's not working or want a new feature?");
                    let issues_url = "https://github.com/KnightroParth/legion-keyboard-custom/issues";
                    if ui.link(issues_url).clicked() {
                        let _ = open::that(issues_url);
                    }
                });
            });

            let version = ui.add(
                eframe::egui::Label::new(format!("Version {}", env!("CARGO_PKG_VERSION"))).sense(eframe::egui::Sense::click()),
            );
            if version.clicked() {
                easter_egg.register_version_click();
            }
            ui.small("Disclaimer: Provided as-is without warranty. Use at your own risk; the authors are not liable for any damages.");
        });

        modal.buttons(ui, |ui| modal.button(ui, "Close"));
    });

    modal
}
