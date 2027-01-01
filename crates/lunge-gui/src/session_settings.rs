//! The "Session settings" dialog: Lunge's own options for one SSO session,
//! saved in Lunge's settings file (`lunge_core::settings`), never in the AWS
//! config. Account tags are set in the account table's Tag column, not here.

use std::collections::BTreeSet;
use std::path::PathBuf;

use eframe::egui::{self, RichText};
use lunge_core::config::SsoSession;
use lunge_core::regions;
use lunge_core::settings::{self, Settings};

use crate::{popup, style};

/// The dialog keeps this width; a long excluded-regions list adds lines.
const DIALOG_WIDTH: f32 = 460.0;

pub struct SessionSettingsDialog {
    /// `None` when there's no folder for the settings file.
    path: Option<PathBuf>,
    session: String,
    start_url: String,
    /// The session's `sso_region`, which new profiles fall back to.
    sso_region: String,
    default_region: Option<String>,
    /// Regions hidden from this session's region dropdowns.
    excluded: BTreeSet<String>,
    /// Why the settings can't be changed right now (unreadable file).
    blocked: Option<String>,
    /// Why the last save failed, if it did.
    error: Option<String>,
}

pub enum Outcome {
    Open,
    Cancelled,
    Saved(Settings),
}

impl SessionSettingsDialog {
    pub fn new(
        path: Option<PathBuf>,
        current: &Result<Settings, String>,
        session: &SsoSession,
    ) -> Self {
        let (default_region, excluded, blocked) = match current {
            Ok(settings) => (
                settings.default_region(&session.name).map(String::from),
                settings
                    .excluded_regions(&session.name)
                    .cloned()
                    .unwrap_or_default(),
                None,
            ),
            Err(e) => (None, BTreeSet::new(), Some(e.clone())),
        };
        Self {
            path,
            session: session.name.clone(),
            start_url: session.start_url.clone(),
            sso_region: session.region.clone(),
            default_region,
            excluded,
            blocked,
            error: None,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome {
        let mut outcome = Outcome::Open;
        let dialog = popup::show(
            ctx,
            "session-settings",
            "Session settings",
            DIALOG_WIDTH,
            |ui| {
                let dark = ui.visuals().dark_mode;
                ui.label(RichText::new(format!("{}  ·  {}", self.session, self.start_url)).weak());
                ui.add_space(10.0);

                ui.label(RichText::new("Default region for new profiles").strong());
                let not_set = format!("Not set (uses the SSO region, {})", self.sso_region);
                let shown = match self.default_region.as_deref() {
                    Some(code) => match regions::name(code) {
                        Some(name) => format!("{code}   {name}"),
                        None => code.to_string(),
                    },
                    None => not_set.clone(),
                };
                ui.add_enabled_ui(self.blocked.is_none(), |ui| {
                    egui::ComboBox::from_id_salt("session-default-region")
                        .selected_text(shown)
                        .width(ui.available_width())
                        .height(320.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.default_region, None, not_set);
                            let offered = regions::REGIONS
                                .iter()
                                .filter(|r| !self.excluded.contains(r.code));
                            for region in offered {
                                let label = format!("{}   {}", region.code, region.name);
                                ui.selectable_value(
                                    &mut self.default_region,
                                    Some(region.code.to_string()),
                                    label,
                                );
                            }
                        });
                });
                ui.label(
                    RichText::new(
                        "Filled in when you name an account. Existing profiles keep their own \
                     region; change those in the Region column.",
                    )
                    .weak(),
                );

                ui.add_space(10.0);
                self.excluded_regions(ui);

                ui.add_space(10.0);
                let location = match &self.path {
                    Some(path) => style::display_path(path),
                    None => "Lunge's settings file".into(),
                };
                ui.label(
                    RichText::new(format!(
                        "Saved in {location}, Lunge's own file. Your AWS config isn't changed."
                    ))
                    .weak()
                    .small(),
                );
                if let Some(message) = self.blocked.as_ref().or(self.error.as_ref()) {
                    ui.add_space(4.0);
                    ui.colored_label(style::error_color(dark), message);
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let can_save = self.blocked.is_none() && self.path.is_some();
                    if ui
                        .add_enabled(can_save, egui::Button::new("Save"))
                        .clicked()
                    {
                        outcome = self.save();
                    }
                    if ui.button("Cancel").clicked() {
                        outcome = Outcome::Cancelled;
                    }
                });
            },
        );
        if dialog.close && matches!(outcome, Outcome::Open) {
            outcome = Outcome::Cancelled;
        }
        outcome
    }

    /// "Excluded regions": a dropdown that adds a region to the list, and
    /// the list itself as chips with an × to take each one off.
    fn excluded_regions(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Excluded regions").strong());
        let enabled = self.blocked.is_none();
        ui.add_enabled_ui(enabled, |ui| {
            let mut add = None;
            // The default region can't be excluded: it would vanish from
            // the dropdowns while still being filled in for new profiles.
            let offered = regions::REGIONS.iter().filter(|r| {
                !self.excluded.contains(r.code) && self.default_region.as_deref() != Some(r.code)
            });
            egui::ComboBox::from_id_salt("session-exclude-region")
                .selected_text("Add a region to exclude…")
                .width(ui.available_width())
                .height(320.0)
                .show_ui(ui, |ui| {
                    for region in offered {
                        let label = format!("{}   {}", region.code, region.name);
                        if ui.selectable_label(false, label).clicked() {
                            add = Some(region.code.to_string());
                        }
                    }
                });
            if let Some(code) = add {
                self.excluded.insert(code);
            }

            if self.excluded.is_empty() {
                ui.label(RichText::new("None excluded.").weak().italics());
                return;
            }
            ui.add_space(4.0);
            // In the dropdown's order (US first), then any codes Lunge
            // doesn't list, such as a region added to AWS since this build.
            let known = regions::REGIONS
                .iter()
                .map(|r| r.code)
                .filter(|c| self.excluded.contains(*c));
            let unknown = self
                .excluded
                .iter()
                .map(String::as_str)
                .filter(|c| regions::name(c).is_none());
            let mut remove = None;
            ui.horizontal_wrapped(|ui| {
                for code in known.chain(unknown) {
                    if region_chip(ui, code) {
                        remove = Some(code.to_string());
                    }
                }
            });
            if let Some(code) = remove {
                self.excluded.remove(&code);
            }
        });
        ui.label(
            RichText::new(
                "Excluded regions don't appear in this session's Region dropdowns. A profile \
                 already set to one still shows it.",
            )
            .weak(),
        );
    }

    fn save(&mut self) -> Outcome {
        let Some(path) = &self.path else {
            return Outcome::Open;
        };
        // Lunge's own file only; nothing under ~/.aws is touched.
        match settings::update(path, |s| {
            s.set_default_region(&self.session, self.default_region.as_deref());
            s.set_excluded_regions(&self.session, &self.excluded);
        }) {
            Ok(saved) => Outcome::Saved(saved),
            Err(e) => {
                self.error = Some(e.to_string());
                Outcome::Open
            }
        }
    }
}

/// An excluded region as a chip: its code (full name on hover) and an ×
/// that takes it off the list. Returns whether the × was clicked.
///
/// Drawn as one widget of known size rather than a frame around a label
/// and button: `horizontal_wrapped` can only wrap items whose size it knows
/// up front, and nested layouts would run off the side of the dialog.
fn region_chip(ui: &mut egui::Ui, code: &str) -> bool {
    const PAD: f32 = 8.0;
    const X_SIZE: f32 = 16.0;
    let font = egui::TextStyle::Small.resolve(ui.style());
    let text_color = ui.visuals().text_color();
    let label = ui
        .painter()
        .layout_no_wrap(code.to_string(), font.clone(), text_color);
    let height = (label.size().y + 6.0).max(X_SIZE + 4.0);
    let size = egui::vec2(PAD + label.size().x + 4.0 + X_SIZE + 2.0, height);
    let (rect, chip) = ui.allocate_exact_size(size, egui::Sense::hover());

    let x_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - 2.0 - X_SIZE / 2.0, rect.center().y),
        egui::vec2(X_SIZE, X_SIZE),
    );
    let x = ui
        .interact(x_rect, chip.id.with("remove"), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("Show {code} in the dropdowns again"));
    x.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, x.enabled(), format!("Remove {code}"))
    });

    if ui.is_rect_visible(rect) {
        let visuals = ui.visuals();
        let painter = ui.painter();
        painter.rect_filled(rect, height / 2.0, visuals.widgets.inactive.weak_bg_fill);
        if x.hovered() {
            painter.circle_filled(
                x_rect.center(),
                X_SIZE / 2.0,
                visuals.widgets.hovered.bg_fill,
            );
        }
        let label_pos = egui::pos2(rect.left() + PAD, rect.center().y - label.size().y / 2.0);
        painter.galley(label_pos, label, text_color);
        let x_color = ui.style().interact(&x).fg_stroke.color;
        painter.text(
            x_rect.center(),
            egui::Align2::CENTER_CENTER,
            "×",
            font,
            x_color,
        );
    }
    // The × has its own tooltip; show the region's name only away from it.
    if !x.hovered()
        && let Some(name) = regions::name(code)
    {
        chip.on_hover_text(name);
    }
    x.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_excluded_regions_wrap_instead_of_widening_the_dialog() {
        let mut dialog = SessionSettingsDialog {
            path: None,
            session: "corp".into(),
            start_url: "https://corp.awsapps.com/start".into(),
            sso_region: "us-east-1".into(),
            default_region: None,
            excluded: regions::REGIONS
                .iter()
                .map(|r| r.code.to_string())
                .collect(),
            blocked: None,
            error: None,
        };
        // A real context, so text has its real width (fonts load on the
        // first pass; measure on the second).
        let ctx = egui::Context::default();
        let (mut width, mut height) = (0.0, 0.0);
        for _ in 0..2 {
            let output = ctx.run_ui(Default::default(), |ui| {
                ui.scope(|ui| {
                    ui.set_width(DIALOG_WIDTH);
                    dialog.excluded_regions(ui);
                    (width, height) = (ui.min_rect().width(), ui.min_rect().height());
                });
            });
            output.drop_without_applying_deltas();
        }
        assert!(width <= DIALOG_WIDTH + 0.5, "grew to {width}px wide");
        // Every region excluded takes several lines of chips.
        assert!(height > 100.0, "only {height}px tall");
    }
}
