//! The "?" pop-up: which version this is, and where to find help.

use eframe::egui::{self, RichText};

use crate::popup;

const SITE: &str = "https://lunge.hightrailstudios.com";

/// Returns whether to keep it open.
pub fn show(ctx: &egui::Context) -> bool {
    let dialog = popup::show(ctx, "about", "About Lunge", 340.0, |ui| {
        ui.label(
            RichText::new(concat!("Lunge ", env!("CARGO_PKG_VERSION")))
                .size(18.0)
                .strong(),
        );
        ui.label(RichText::new("AWS sign-in sessions, by High Trail Studios").weak());
        ui.add_space(12.0);
        ui.label("Help and documentation:");
        ui.hyperlink_to(SITE.trim_start_matches("https://"), SITE)
            .on_hover_text("Open in your browser");
        ui.add_space(14.0);
        ui.button("Close").clicked()
    });
    !(dialog.close || dialog.inner)
}
