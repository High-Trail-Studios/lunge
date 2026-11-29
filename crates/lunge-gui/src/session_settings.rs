//! The "Session settings" dialog: Lunge's own options for one SSO session,
//! saved in Lunge's settings file (`lunge_core::settings`), never in the AWS
//! config. Account tags are set from the account table (right-click a row);
//! this dialog only says how.

use std::path::PathBuf;

use eframe::egui::{self, RichText};
use lunge_core::config::SsoSession;
use lunge_core::regions;
use lunge_core::settings::{self, Settings};

use crate::style;

pub struct SessionSettingsDialog {
    /// `None` when there's no folder for the settings file.
    path: Option<PathBuf>,
    session: String,
    start_url: String,
    /// The session's `sso_region`, which new profiles fall back to.
    sso_region: String,
    default_region: Option<String>,
    tagged: usize,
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
        let (default_region, tagged, blocked) = match current {
            Ok(settings) => {
                let entry = settings.session(&session.name);
                (
                    entry.and_then(|s| s.default_region.clone()),
                    entry.map_or(0, |s| s.account_tags.len()),
                    None,
                )
            }
            Err(e) => (None, 0, Some(e.clone())),
        };
        Self {
            path,
            session: session.name.clone(),
            start_url: session.start_url.clone(),
            sso_region: session.region.clone(),
            default_region,
            tagged,
            blocked,
            error: None,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome {
        let mut outcome = Outcome::Open;
        let modal = egui::Modal::new(egui::Id::unique("session-settings")).show(ctx, |ui| {
            ui.set_width(460.0);
            let dark = ui.visuals().dark_mode;
            ui.heading("Session settings");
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
                        for region in regions::REGIONS {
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
            ui.label(RichText::new("Account tags").strong());
            let count = match self.tagged {
                0 => "No accounts tagged yet.".to_string(),
                1 => "1 account tagged.".to_string(),
                n => format!("{n} accounts tagged."),
            };
            ui.label(format!(
                "{count} Right-click an account in the table to tag it Production, Staging, \
                 Development, Test, or Sandbox; its rows take that color."
            ));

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
        });
        if modal.should_close() && matches!(outcome, Outcome::Open) {
            outcome = Outcome::Cancelled;
        }
        outcome
    }

    fn save(&mut self) -> Outcome {
        let Some(path) = &self.path else {
            return Outcome::Open;
        };
        // Lunge's own file only; nothing under ~/.aws is touched.
        match settings::update(path, |s| {
            s.set_default_region(&self.session, self.default_region.as_deref());
        }) {
            Ok(saved) => Outcome::Saved(saved),
            Err(e) => {
                self.error = Some(e.to_string());
                Outcome::Open
            }
        }
    }
}
