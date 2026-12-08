//! The "Add an access key" pane: creates a single-account (access-key)
//! profile from a profile name, access key ID, secret access key, and
//! default region.
//!
//! PREFER THE CLI: Save runs `aws configure --profile NAME` and types the
//! answers into its prompts (`lunge_core::access_keys`), so the AWS CLI
//! writes its own credentials and config files.
//!
//! NO CREDENTIAL CUSTODY (owner-approved exception, 2026-12-07): the secret
//! sits in this form's masked field only while you type it. Save moves it
//! into a zeroing `SecretKey` and wipes the field; leaving the pane wipes it
//! too, along with the text field's undo history. It's never shown, logged,
//! or saved (egui memory isn't persisted).

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use eframe::egui::{self, RichText, Ui};
use lunge_core::access_keys::{self, NewAccessKeyProfile, SecretKey};
use lunge_core::login::AwsCli;
use lunge_core::regions;

use crate::style;

/// The secret field's widget id, so its undo history can be dropped.
const SECRET_FIELD: &str = "add-access-key-secret";

#[derive(Default)]
pub struct AddAccessKeyForm {
    name: String,
    access_key_id: String,
    /// Masked in the UI; wiped on save, on leaving the pane, and on drop.
    secret: String,
    /// Empty until one is chosen.
    region: String,
    saving: Option<Receiver<Result<String, String>>>,
    error: Option<String>,
    /// The secret field's widget state still holds typed text.
    forget_widget: bool,
}

/// Where the profile would be written and what's already there.
pub struct Target<'a> {
    pub config_path: PathBuf,
    /// `None` when there's no home folder to put it in.
    pub credentials_path: Option<PathBuf>,
    /// Profile names already in use, in either file.
    pub taken: &'a [String],
}

impl Drop for AddAccessKeyForm {
    fn drop(&mut self) {
        access_keys::wipe_string(&mut self.secret);
    }
}

impl AddAccessKeyForm {
    /// The new profile's name once the CLI has written it; the form resets.
    /// Also drops the secret field's widget state once the secret is gone.
    /// Call every frame.
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<String> {
        if self.forget_widget && self.secret.is_empty() {
            ctx.data_mut(|d| {
                d.remove::<egui::text_edit::TextEditState>(egui::Id::unique(SECRET_FIELD));
            });
            self.forget_widget = false;
        }
        let result = match self.saving.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("the save stopped unexpectedly; check your AWS files".into())
            }
        };
        self.saving = None;
        match result {
            Ok(name) => {
                let mut fresh = Self::default();
                fresh.forget_widget = true;
                *self = fresh;
                Some(name)
            }
            Err(e) => {
                self.error = Some(format!("{e}. Enter the secret access key again to retry."));
                None
            }
        }
    }

    /// Wipes the typed secret (when you leave the pane).
    pub fn clear_secret(&mut self) {
        access_keys::wipe_string(&mut self.secret);
        self.forget_widget = true;
    }

    /// Why Save is unavailable, if it is.
    fn problem(&self, target: &Target<'_>) -> Option<String> {
        if target.credentials_path.is_none() {
            return Some(
                "can't tell where your AWS credentials file lives (no home folder found)".into(),
            );
        }
        if let Err(message) = access_keys::validate(
            &self.name,
            &self.access_key_id,
            self.secret.as_bytes(),
            &self.region,
        ) {
            return Some(message);
        }
        if target.taken.contains(&self.name) {
            return Some(format!("a profile named \"{}\" already exists", self.name));
        }
        None
    }

    pub fn show(&mut self, ui: &mut Ui, cli: &AwsCli, target: &Target<'_>) {
        let busy = self.saving.is_some();
        let dark = ui.visuals().dark_mode;
        ui.heading("Add an access key");
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                "For an IAM user's long-term access key. Lunge hands it to the AWS CLI, \
                 which saves it in its own files; Lunge doesn't keep a copy.",
            )
            .wrap(),
        );
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Long-term keys don't expire, so a leaked one stays usable until someone \
                     deactivates it. Where you can, use an SSO session instead: it gives \
                     short-lived credentials.",
                )
                .weak(),
            )
            .wrap(),
        );
        ui.add_space(10.0);

        let width = ui.available_width().min(460.0);
        label(ui, "Profile name");
        ui.add_enabled(
            !busy,
            egui::TextEdit::singleline(&mut self.name)
                .hint_text("dev-admin")
                .desired_width(width),
        );
        help(ui, "What you'll pass as --profile, or set as AWS_PROFILE.");

        label(ui, "Access key ID");
        ui.add_enabled(
            !busy,
            egui::TextEdit::singleline(&mut self.access_key_id)
                .hint_text("AKIA…")
                .font(egui::TextStyle::Monospace)
                .desired_width(width),
        );
        help(ui, "From the IAM console, or the .csv file you downloaded.");

        label(ui, "Secret access key");
        // NO CREDENTIAL CUSTODY: masked, and wiped as described above.
        ui.add_enabled(
            !busy,
            egui::TextEdit::singleline(&mut self.secret)
                .id(egui::Id::unique(SECRET_FIELD))
                .password(true)
                .desired_width(width),
        );
        help(ui, "Shown only once, when the key was created.");

        label(ui, "Default region");
        ui.add_enabled_ui(!busy, |ui| region_picker(ui, &mut self.region));
        help(
            ui,
            "Where commands using this profile run unless told otherwise.",
        );

        ui.add_space(6.0);
        let problem = self.problem(target);
        ui.horizontal(|ui| {
            let can_save = problem.is_none() && !busy;
            let save = ui
                .add_enabled(can_save, egui::Button::new("Save"))
                .on_hover_text("Have the AWS CLI save this profile");
            if busy {
                ui.spinner();
                ui.label("Running aws configure…");
            } else if let Some(problem) = &problem {
                ui.label(RichText::new(problem).weak());
            }
            if can_save && save.clicked() {
                self.start(ui.ctx(), cli.clone(), target);
            }
        });
        if let Some(error) = &self.error {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(error).color(style::error_color(dark))).wrap());
        }

        ui.add_space(14.0);
        ui.label(RichText::new("WHAT SAVE RUNS").small().weak().strong());
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(10, 6))
            .corner_radius(4.0)
            .fill(ui.visuals().extreme_bg_color)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "$ {}",
                        NewAccessKeyProfile::command(self.name.trim())
                    ))
                    .monospace()
                    .small(),
                );
            });
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Lunge types your answers into its prompts (output format left unset). \
                     The keys reach the CLI through a pipe, never on a command line where \
                     other users could see them. The CLI writes the keys to your credentials \
                     file and the region to your config file; Lunge then checks they landed.",
                )
                .weak(),
            )
            .wrap(),
        );
    }

    fn start(&mut self, ctx: &egui::Context, cli: AwsCli, target: &Target<'_>) {
        let (tx, rx) = mpsc::channel();
        // NO CREDENTIAL CUSTODY: the secret moves out of the field into a
        // zeroing SecretKey, which the worker drops once the CLI has it.
        let secret = SecretKey::new(std::mem::take(&mut self.secret));
        self.forget_widget = true;
        let new = NewAccessKeyProfile {
            name: self.name.clone(),
            access_key_id: self.access_key_id.clone(),
            secret_access_key: secret,
            region: self.region.clone(),
        };
        let config_path = target.config_path.clone();
        let credentials_path = target.credentials_path.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let name = new.name.clone();
            let result = cli
                .create_access_key_profile(&config_path, credentials_path.as_deref(), new)
                .map(|()| name)
                .map_err(|e| e.to_string());
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.error = None;
        self.saving = Some(rx);
    }
}

fn label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).strong());
}

fn help(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).weak().small()).wrap());
    ui.add_space(8.0);
}

/// A dropdown of the regions Lunge knows, by code and name.
fn region_picker(ui: &mut Ui, region: &mut String) {
    let shown = if region.is_empty() {
        "Choose a region".to_string()
    } else {
        match regions::name(region) {
            Some(name) => format!("{region}  ·  {name}"),
            None => region.clone(),
        }
    };
    egui::ComboBox::from_id_salt("add-access-key-region")
        .selected_text(shown)
        .width(320.0)
        .height(360.0)
        .show_ui(ui, |ui| {
            for r in regions::REGIONS {
                ui.selectable_value(
                    region,
                    r.code.to_string(),
                    format!("{}  ·  {}", r.code, r.name),
                );
            }
        });
}
