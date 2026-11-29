//! Lunge's own settings: options per SSO session, such as the default region
//! for new profiles and environment tags (Production, Staging, …) for
//! accounts.
//!
//! They live in Lunge's own file, never in `~/.aws` (owner decision
//! 2026-11-28): Lunge changes AWS files only through the AWS CLI, and these
//! options mean nothing to the CLI. The file is JSON:
//!
//! - Linux and other Unix: `$XDG_CONFIG_HOME/lunge/settings.json`, or
//!   `~/.config/lunge/settings.json`
//! - macOS: `~/Library/Application Support/lunge/settings.json`
//! - Windows: `%APPDATA%\lunge\config\settings.json`
//!
//! NO CREDENTIAL CUSTODY: the file holds session names, account IDs, region
//! codes, and tag names. Never tokens, keys, or anything from the SSO cache.
//!
//! Lunge never overwrites a settings file it can't read: a file that doesn't
//! parse, or that a newer Lunge wrote, makes the settings read-only until
//! it's fixed, so hand edits and newer data aren't lost.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::rename;

pub const FILE_NAME: &str = "settings.json";

/// The file format this Lunge reads and writes. A file with a higher number
/// came from a newer Lunge and is left alone.
pub const VERSION: u32 = 1;

/// Every Lunge setting that's saved in the settings file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default = "current_version")]
    pub version: u32,
    /// Keyed by SSO session name (`[sso-session NAME]` in the AWS config).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sessions: BTreeMap<String, SessionSettings>,
}

fn current_version() -> u32 {
    VERSION
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: VERSION,
            sessions: BTreeMap::new(),
        }
    }
}

/// One SSO session's options.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionSettings {
    /// Suggested as the region when creating a profile for one of this
    /// session's accounts. Existing profiles keep their own region.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_region: Option<String>,
    /// Keyed by 12-digit account ID; a tag applies to every role in it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub account_tags: BTreeMap<String, Tag>,
    /// Region codes left out of this session's region dropdowns, for
    /// regions you never use. A profile already set to one still shows it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub excluded_regions: BTreeSet<String>,
}

impl SessionSettings {
    fn is_empty(&self) -> bool {
        self.default_region.is_none()
            && self.account_tags.is_empty()
            && self.excluded_regions.is_empty()
    }
}

/// An account's environment. A fixed set rather than free colors, so each
/// tag has a meaning, a color tuned for both themes, and a text label (color
/// is never the only signal).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tag {
    Production,
    Staging,
    Development,
    Test,
    Sandbox,
}

impl Tag {
    pub const ALL: [Tag; 5] = [
        Tag::Production,
        Tag::Staging,
        Tag::Development,
        Tag::Test,
        Tag::Sandbox,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tag::Production => "Production",
            Tag::Staging => "Staging",
            Tag::Development => "Development",
            Tag::Test => "Test",
            Tag::Sandbox => "Sandbox",
        }
    }

    /// A short form for badges in the account table.
    pub fn short(self) -> &'static str {
        match self {
            Tag::Production => "PROD",
            Tag::Staging => "STAGING",
            Tag::Development => "DEV",
            Tag::Test => "TEST",
            Tag::Sandbox => "SANDBOX",
        }
    }
}

impl fmt::Display for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl Settings {
    pub fn session(&self, name: &str) -> Option<&SessionSettings> {
        self.sessions.get(name)
    }

    pub fn default_region(&self, session: &str) -> Option<&str> {
        self.session(session)?.default_region.as_deref()
    }

    pub fn account_tag(&self, session: &str, account_id: &str) -> Option<Tag> {
        self.session(session)?.account_tags.get(account_id).copied()
    }

    /// Sets or clears (`None`, or an empty string) a session's default region.
    pub fn set_default_region(&mut self, session: &str, region: Option<&str>) {
        let region = region.map(str::trim).filter(|r| !r.is_empty());
        self.edit_session(session, |s| s.default_region = region.map(String::from));
    }

    /// The regions hidden from a session's region dropdowns.
    pub fn excluded_regions(&self, session: &str) -> Option<&BTreeSet<String>> {
        self.session(session).map(|s| &s.excluded_regions)
    }

    /// Replaces a session's excluded regions. Blank codes are ignored.
    pub fn set_excluded_regions<I, S>(&mut self, session: &str, regions: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let regions: BTreeSet<String> = regions
            .into_iter()
            .map(|r| r.as_ref().trim().to_string())
            .filter(|r| !r.is_empty())
            .collect();
        self.edit_session(session, |s| s.excluded_regions = regions);
    }

    /// Tags an account, or removes its tag with `None`.
    pub fn set_account_tag(&mut self, session: &str, account_id: &str, tag: Option<Tag>) {
        self.edit_session(session, |s| match tag {
            Some(tag) => {
                s.account_tags.insert(account_id.to_string(), tag);
            }
            None => {
                s.account_tags.remove(account_id);
            }
        });
    }

    /// Applies `change` to a session's entry, dropping the entry if it ends
    /// up empty so the file doesn't collect blank sessions.
    fn edit_session(&mut self, session: &str, change: impl FnOnce(&mut SessionSettings)) {
        let entry = self.sessions.entry(session.to_string()).or_default();
        change(entry);
        if entry.is_empty() {
            self.sessions.remove(session);
        }
    }
}

#[derive(Debug)]
pub enum SettingsError {
    /// No home folder (or `%APPDATA%` on Windows) to put the file in.
    NoPath,
    Read(PathBuf, io::Error),
    /// The file isn't valid settings JSON. The message gives a line and
    /// column; fix the file or move it aside.
    Parse(PathBuf, String),
    /// Written by a newer Lunge; left alone so its data isn't lost.
    TooNew(PathBuf, u32),
    Write(PathBuf, io::Error),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SettingsError::NoPath => {
                f.write_str("couldn't find a folder for Lunge's settings (no home folder)")
            }
            SettingsError::Read(path, e) => write!(f, "couldn't read {}: {e}", path.display()),
            SettingsError::Parse(path, message) => write!(
                f,
                "{} isn't valid Lunge settings ({message}); fix or move it aside, and Lunge leaves it alone until then",
                path.display()
            ),
            SettingsError::TooNew(path, version) => write!(
                f,
                "{} is from a newer Lunge (format {version}); update Lunge to change these settings",
                path.display()
            ),
            SettingsError::Write(path, e) => write!(f, "couldn't save {}: {e}", path.display()),
        }
    }
}

impl std::error::Error for SettingsError {}

/// Where the settings file goes on this platform (see the module docs).
pub fn default_path() -> Option<PathBuf> {
    config_dir(
        Platform::current(),
        |key| std::env::var_os(key),
        std::env::home_dir(),
    )
    .map(|dir| dir.join(FILE_NAME))
}

#[derive(Debug, Clone, Copy)]
enum Platform {
    Unix,
    MacOs,
    Windows,
}

impl Platform {
    fn current() -> Self {
        if cfg!(windows) {
            Platform::Windows
        } else if cfg!(target_os = "macos") {
            Platform::MacOs
        } else {
            Platform::Unix
        }
    }
}

/// Lunge's settings folder, named `lunge` like eframe's folder for window
/// and display preferences. On macOS it's the same folder (beside
/// `app.ron`); on Windows, `config\` next to eframe's `data\`; on Linux,
/// the XDG config folder rather than eframe's data folder.
fn config_dir(
    platform: Platform,
    env: impl Fn(&str) -> Option<OsString>,
    home: Option<PathBuf>,
) -> Option<PathBuf> {
    // Like the XDG spec says, ignore relative paths in these variables.
    let absolute = |key: &str| env(key).map(PathBuf::from).filter(|p| p.is_absolute());
    match platform {
        Platform::Unix => absolute("XDG_CONFIG_HOME")
            .or_else(|| home.map(|h| h.join(".config")))
            .map(|dir| dir.join("lunge")),
        Platform::MacOs => {
            home.map(|h| h.join("Library").join("Application Support").join("lunge"))
        }
        Platform::Windows => absolute("APPDATA").map(|dir| dir.join("lunge").join("config")),
    }
}

/// Reads the settings file. A missing file is just the defaults.
pub fn load(path: &Path) -> Result<Settings, SettingsError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Settings::default()),
        Err(e) => return Err(SettingsError::Read(path.to_path_buf(), e)),
    };
    // Check the version first, so a newer file whose fields this Lunge
    // doesn't know reports "newer Lunge" rather than a parse error.
    #[derive(Deserialize)]
    struct Header {
        #[serde(default = "current_version")]
        version: u32,
    }
    if let Ok(header) = serde_json::from_str::<Header>(&text)
        && header.version > VERSION
    {
        return Err(SettingsError::TooNew(path.to_path_buf(), header.version));
    }
    serde_json::from_str(&text).map_err(|e| SettingsError::Parse(path.to_path_buf(), e.to_string()))
}

/// Re-reads the file, applies `change`, and saves it if anything changed.
/// Reading first means two Lunge windows don't undo each other's changes,
/// and a file that can't be read is never overwritten. Returns the settings
/// as saved.
pub fn update(path: &Path, change: impl FnOnce(&mut Settings)) -> Result<Settings, SettingsError> {
    let before = load(path)?;
    let mut settings = before.clone();
    change(&mut settings);
    if settings != before {
        save(path, &settings)?;
    }
    Ok(settings)
}

/// Writes the whole file atomically: a temporary file in the same folder,
/// synced, then moved over the old one. A symlinked settings file (say, from
/// a dotfiles repo) is written through, not replaced by a plain file.
fn save(path: &Path, settings: &Settings) -> Result<(), SettingsError> {
    let error = |e| SettingsError::Write(path.to_path_buf(), e);
    let target = match std::fs::canonicalize(path) {
        Ok(real) => rename::without_verbatim_prefix(real),
        Err(e) if e.kind() == io::ErrorKind::NotFound => path.to_path_buf(),
        Err(e) => return Err(error(e)),
    };
    let dir = target
        .parent()
        .ok_or_else(|| error(io::Error::other("settings path has no folder")))?;
    std::fs::create_dir_all(dir).map_err(error)?;

    let mut text = serde_json::to_string_pretty(settings)
        .map_err(|e| error(io::Error::other(e.to_string())))?;
    text.push('\n');

    let temp = dir.join(format!(".{FILE_NAME}.tmp-{}", std::process::id()));
    // A leftover from a crash of an earlier process with the same ID.
    let _ = std::fs::remove_file(&temp);
    if let Err(e) =
        write_new_file(&temp, text.as_bytes()).and_then(|()| rename::replace(&temp, &target))
    {
        let _ = std::fs::remove_file(&temp);
        return Err(error(e));
    }
    Ok(())
}

/// Creates `path` (failing if it exists) readable only by you on Unix,
/// writes `bytes`, and syncs to disk.
fn write_new_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lunge").join(FILE_NAME);
        (dir, path)
    }

    #[test]
    fn a_missing_file_is_the_defaults() {
        let (_dir, path) = temp_path();
        assert_eq!(load(&path).unwrap(), Settings::default());
    }

    #[test]
    fn update_creates_the_folder_and_round_trips() {
        let (_dir, path) = temp_path();
        let saved = update(&path, |s| {
            s.set_default_region("corp", Some("us-west-2"));
            s.set_account_tag("corp", "111122223333", Some(Tag::Production));
            s.set_account_tag("corp", "444455556666", Some(Tag::Development));
        })
        .unwrap();

        let loaded = load(&path).unwrap();
        assert_eq!(loaded, saved);
        assert_eq!(loaded.default_region("corp"), Some("us-west-2"));
        assert_eq!(
            loaded.account_tag("corp", "111122223333"),
            Some(Tag::Production)
        );
        assert_eq!(loaded.account_tag("corp", "999999999999"), None);
        assert_eq!(loaded.account_tag("other", "111122223333"), None);

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""production""#), "{text}");
        assert!(text.contains(r#""version": 1"#), "{text}");
    }

    #[test]
    fn clearing_everything_drops_the_session_entry() {
        let mut settings = Settings::default();
        settings.set_default_region("corp", Some("eu-west-1"));
        settings.set_account_tag("corp", "111122223333", Some(Tag::Staging));
        settings.set_excluded_regions("corp", ["me-south-1"]);
        settings.set_default_region("corp", Some("  "));
        settings.set_account_tag("corp", "111122223333", None);
        settings.set_excluded_regions("corp", [" "]);
        assert!(settings.sessions.is_empty());
    }

    #[test]
    fn excluded_regions_round_trip_sorted() {
        let (_dir, path) = temp_path();
        update(&path, |s| {
            s.set_excluded_regions("corp", ["me-south-1", "af-south-1", "me-south-1"]);
        })
        .unwrap();
        let loaded = load(&path).unwrap();
        let excluded: Vec<_> = loaded
            .excluded_regions("corp")
            .unwrap()
            .iter()
            .map(String::as_str)
            .collect();
        assert_eq!(excluded, ["af-south-1", "me-south-1"]);
        assert_eq!(loaded.excluded_regions("other"), None);
    }

    #[test]
    fn an_unchanged_update_writes_nothing() {
        let (_dir, path) = temp_path();
        update(&path, |_| {}).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn a_broken_file_is_never_overwritten() {
        let (_dir, path) = temp_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let broken = r#"{"sessions": {"corp": {"account_tags": {"1": "prodd"}}}}"#;
        std::fs::write(&path, broken).unwrap();

        let err = update(&path, |s| s.set_default_region("corp", Some("us-east-1"))).unwrap_err();
        assert!(matches!(err, SettingsError::Parse(..)), "{err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
    }

    #[test]
    fn unknown_fields_are_an_error_rather_than_dropped_on_save() {
        let (_dir, path) = temp_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"version": 1, "favorites": []}"#).unwrap();
        assert!(matches!(load(&path), Err(SettingsError::Parse(..))));
    }

    #[test]
    fn a_newer_file_is_left_alone() {
        let (_dir, path) = temp_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let newer = r#"{"version": 2, "something_new": true}"#;
        std::fs::write(&path, newer).unwrap();

        let err = update(&path, |s| s.set_default_region("corp", Some("us-east-1"))).unwrap_err();
        assert!(matches!(err, SettingsError::TooNew(_, 2)), "{err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), newer);
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_private_and_symlinks_are_written_through() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, path) = temp_path();
        let real = dir.path().join("dotfiles").join(FILE_NAME);
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        std::fs::write(&real, "{}").unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&real, &path).unwrap();

        update(&path, |s| s.set_default_region("corp", Some("us-east-2"))).unwrap();

        assert!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            load(&real).unwrap().default_region("corp"),
            Some("us-east-2")
        );
        let mode = std::fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn config_folder_per_platform() {
        // temp_dir() is absolute on every OS, so these run anywhere.
        let base = std::env::temp_dir();
        let home = base.join("home");
        let xdg = base.join("xdg");
        let appdata = base.join("appdata");
        let env = |key: &str| match key {
            "XDG_CONFIG_HOME" => Some(xdg.clone().into_os_string()),
            "APPDATA" => Some(appdata.clone().into_os_string()),
            _ => None,
        };
        let none = |_: &str| None;
        let relative = |_: &str| Some(OsString::from("relative/dir"));

        assert_eq!(
            config_dir(Platform::Unix, env, Some(home.clone())),
            Some(xdg.join("lunge"))
        );
        assert_eq!(
            config_dir(Platform::Unix, none, Some(home.clone())),
            Some(home.join(".config").join("lunge"))
        );
        assert_eq!(
            config_dir(Platform::Unix, relative, Some(home.clone())),
            Some(home.join(".config").join("lunge"))
        );
        assert_eq!(
            config_dir(Platform::MacOs, env, Some(home.clone())),
            Some(
                home.join("Library")
                    .join("Application Support")
                    .join("lunge")
            )
        );
        assert_eq!(
            config_dir(Platform::Windows, env, Some(home.clone())),
            Some(appdata.join("lunge").join("config"))
        );
        assert_eq!(config_dir(Platform::Windows, none, Some(home)), None);
        assert_eq!(config_dir(Platform::Unix, none, None), None);
    }
}
