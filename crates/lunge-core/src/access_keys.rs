//! Adding an access-key ("single account") profile, through the AWS CLI.
//!
//! PREFER THE CLI (owner decision 2026-12-07): Lunge runs
//! `aws configure --profile NAME` and answers its four prompts on stdin
//! (access key ID, secret access key, region, output format), so the AWS CLI
//! itself writes the keys to its credentials file and the region to its
//! config file. Lunge never writes either file for this.
//!
//! NO CREDENTIAL CUSTODY (owner-approved exception, 2026-12-07): the keys
//! the user types are held in memory only until they're piped to the CLI.
//! They are never put on a command line (`aws configure set
//! aws_secret_access_key …` would show the secret to other local users via
//! `ps`), never written to a temporary file (`aws configure import` needs
//! one), never logged, and never kept after the CLI exits. The secret lives
//! in a [`SecretKey`], which zeroes its bytes when dropped and is redacted in
//! `Debug`.
//!
//! Afterwards Lunge re-reads the files (key values stay masked, as always)
//! and checks the profile is there, with its keys in the credentials file
//! and the region entered, so a misplaced or partial write is reported.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::config::{self, ConfigError, KeySource};
use crate::login::AwsCli;
use crate::regions;
use crate::rename::{self, RenameError};

/// A secret access key: zeroed when dropped, never shown by `Debug`, and
/// deliberately not `Clone` or `Display`.
pub struct SecretKey(Vec<u8>);

impl SecretKey {
    /// Takes the typed value, trimmed of surrounding whitespace (a paste
    /// often brings a newline along).
    pub fn new(value: String) -> Self {
        let mut bytes = value.into_bytes();
        let start = bytes
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .unwrap_or(bytes.len());
        let end = bytes
            .iter()
            .rposition(|b| !b.is_ascii_whitespace())
            .map_or(start, |i| i + 1);
        let trimmed = bytes[start..end].to_vec();
        wipe(&mut bytes);
        Self(trimmed)
    }

    fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretKey(redacted)")
    }
}

impl Drop for SecretKey {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// Overwrites a buffer holding a secret. Best effort: copies made earlier
/// (by reallocation while it grew, say) aren't reached.
pub fn wipe(bytes: &mut [u8]) {
    bytes.fill(0);
    std::hint::black_box(bytes);
}

/// Wipes a `String` holding a secret and leaves it empty.
pub fn wipe_string(value: &mut String) {
    let mut bytes = std::mem::take(value).into_bytes();
    wipe(&mut bytes);
}

/// What to create.
#[derive(Debug)]
pub struct NewAccessKeyProfile {
    pub name: String,
    pub access_key_id: String,
    pub secret_access_key: SecretKey,
    /// Default region; required.
    pub region: String,
}

impl NewAccessKeyProfile {
    /// The access key ID as it'll be sent: trimmed.
    fn key_id(&self) -> &str {
        self.access_key_id.trim()
    }

    /// Why this can't be created, if it can't. Doesn't check whether the
    /// name is taken.
    pub fn validate(&self) -> Result<(), String> {
        validate(
            &self.name,
            &self.access_key_id,
            self.secret_access_key.as_bytes(),
            &self.region,
        )
    }

    /// The command Save runs, for display. The keys aren't in it: they go
    /// to the CLI's prompts.
    pub fn command(name: &str) -> String {
        let name = if name.is_empty() { "NAME" } else { name };
        format!("aws configure --profile {name}")
    }
}

/// The form-level checks, on plain values, so the GUI can say what's wrong
/// as the user types without building a [`NewAccessKeyProfile`].
pub fn validate(
    name: &str,
    access_key_id: &str,
    secret: &[u8],
    region: &str,
) -> Result<(), String> {
    rename::validate_name(name).map_err(|e: RenameError| e.to_string())?;
    let key_id = access_key_id.trim();
    if key_id.is_empty() {
        return Err("enter the access key ID".into());
    }
    if key_id.starts_with("ASIA") {
        return Err(
            "keys starting with ASIA are temporary and need a session token, which this \
             form doesn't take; use a long-term key (AKIA…) or an SSO session"
                .into(),
        );
    }
    // IAM documents 16-128 characters; real ones are 20, uppercase and digits.
    if !(16..=128).contains(&key_id.len())
        || !key_id
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return Err("the access key ID should look like AKIAIOSFODNN7EXAMPLE".into());
    }
    let secret = trim_ascii(secret);
    if secret.is_empty() {
        return Err("enter the secret access key".into());
    }
    // A line break would spill into the next prompt's answer.
    if secret
        .iter()
        .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err("the secret access key can't contain spaces or line breaks".into());
    }
    if region.is_empty() {
        return Err("choose a default region".into());
    }
    if !regions::looks_like_region(region) {
        return Err(format!("\"{region}\" isn't a region code"));
    }
    Ok(())
}

fn trim_ascii(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(start, |i| i + 1);
    &bytes[start..end]
}

#[derive(Debug)]
pub enum AccessKeyError {
    Invalid(String),
    NameTaken(String),
    /// No credentials file location (no home folder).
    NoCredentialsPath,
    Config(ConfigError),
    CliNotFound(PathBuf),
    Spawn(io::Error),
    /// The CLI exited with an error.
    Failed(String),
    /// The CLI reported success but the files don't hold what was entered.
    Mismatch(String),
}

impl fmt::Display for AccessKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => write!(f, "{message}"),
            Self::NameTaken(name) => write!(f, "a profile named \"{name}\" already exists"),
            Self::NoCredentialsPath => write!(
                f,
                "can't tell where your AWS credentials file lives (no home folder found)"
            ),
            Self::Config(e) => write!(f, "{e}"),
            Self::CliNotFound(program) => write!(
                f,
                "the AWS CLI ({}) wasn't found; install AWS CLI v2 and make sure it's on PATH",
                program.display()
            ),
            Self::Spawn(e) => write!(f, "couldn't run the AWS CLI: {e}"),
            Self::Failed(message) => {
                write!(f, "the AWS CLI couldn't add the profile: {message}")
            }
            Self::Mismatch(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for AccessKeyError {}

/// Environment variables that would make `aws configure` treat a value as
/// already set (and skip writing it) or aim it at another profile.
const CLEARED_ENV: [&str; 9] = [
    "AWS_PROFILE",
    "AWS_DEFAULT_PROFILE",
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "AWS_SECURITY_TOKEN",
    "AWS_REGION",
    "AWS_DEFAULT_REGION",
    "AWS_DEFAULT_OUTPUT",
];

impl AwsCli {
    /// Creates an access-key profile with `aws configure --profile NAME`,
    /// writing to the files at `config_path` and `credentials_path`, then
    /// checks what the CLI wrote. Takes `new` by value so the secret is
    /// dropped (and zeroed) when this returns. Blocking: call it off the UI
    /// thread.
    pub fn create_access_key_profile(
        &self,
        config_path: &Path,
        credentials_path: Option<&Path>,
        new: NewAccessKeyProfile,
    ) -> Result<(), AccessKeyError> {
        new.validate().map_err(AccessKeyError::Invalid)?;
        let credentials_path = credentials_path.ok_or(AccessKeyError::NoCredentialsPath)?;
        // `aws configure --profile X` would quietly overwrite an existing X.
        let taken = config::all_profile_names(config_path, Some(credentials_path))
            .map_err(AccessKeyError::Config)?;
        if taken.contains(&new.name) {
            return Err(AccessKeyError::NameTaken(new.name.clone()));
        }
        self.answer_configure_prompts(config_path, credentials_path, &new)?;
        verify(config_path, credentials_path, &new.name, &new.region)
    }

    fn answer_configure_prompts(
        &self,
        config_path: &Path,
        credentials_path: &Path,
        new: &NewAccessKeyProfile,
    ) -> Result<(), AccessKeyError> {
        use std::io::Write;

        let mut command = self.command();
        command
            .args(["configure", "--profile", &new.name])
            .arg("--no-cli-auto-prompt")
            // Write exactly the files Lunge read.
            .env("AWS_CONFIG_FILE", config_path)
            .env("AWS_SHARED_CREDENTIALS_FILE", credentials_path);
        for var in CLEARED_ENV {
            command.env_remove(var);
        }
        let mut child = command
            .stdin(Stdio::piped())
            // The prompts (with masked current values); nothing to show.
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match e.kind() {
                io::ErrorKind::NotFound => AccessKeyError::CliNotFound(self.program.clone()),
                _ => AccessKeyError::Spawn(e),
            })?;
        if let Some(mut stdin) = child.stdin.take() {
            // NO CREDENTIAL CUSTODY: the answers, secret included, exist
            // only in this buffer and the pipe, and the buffer is wiped
            // straight after. The empty last answer leaves the output
            // format unset.
            let mut input = Vec::with_capacity(128);
            input.extend_from_slice(new.key_id().as_bytes());
            input.push(b'\n');
            input.extend_from_slice(new.secret_access_key.as_bytes());
            input.push(b'\n');
            input.extend_from_slice(new.region.as_bytes());
            input.extend_from_slice(b"\n\n");
            // A write error means the CLI exited early; its status says why.
            let _ = stdin.write_all(&input);
            wipe(&mut input);
            // Dropping stdin closes it, so any unexpected extra prompt sees
            // end of input instead of waiting forever.
        }
        let output = child.wait_with_output().map_err(AccessKeyError::Spawn)?;
        if output.status.success() {
            Ok(())
        } else {
            Err(AccessKeyError::Failed(cli_error(&output.stderr)))
        }
    }
}

/// The CLI's last meaningful stderr line. Stderr never holds the answers:
/// the CLI writes its prompts to stdout and doesn't echo input.
fn cli_error(stderr: &[u8]) -> String {
    let stderr = String::from_utf8_lossy(stderr);
    let line = stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let detail = line.trim_start_matches("aws: [ERROR]:").trim();
    if detail.is_empty() {
        "it stopped without saying why; try `aws configure --profile NAME` in a terminal".into()
    } else {
        detail.to_string()
    }
}

/// Checks the profile now exists with its keys in the credentials file and
/// the region entered. NO CREDENTIAL CUSTODY: key values are masked as the
/// files are parsed; only their presence is seen.
fn verify(
    config_path: &Path,
    credentials_path: &Path,
    name: &str,
    region: &str,
) -> Result<(), AccessKeyError> {
    let config =
        config::load(config_path, Some(credentials_path)).map_err(AccessKeyError::Config)?;
    let Some(profile) = config.access_key_profiles.iter().find(|p| p.name == name) else {
        return Err(AccessKeyError::Mismatch(format!(
            "the AWS CLI reported success but profile \"{name}\" has no keys in {}; \
             run `aws configure --profile {name}` in a terminal instead",
            credentials_path.display()
        )));
    };
    if profile.source != KeySource::CredentialsFile {
        return Err(AccessKeyError::Mismatch(format!(
            "the AWS CLI put profile \"{name}\"'s keys somewhere other than {}; check \
             your AWS files",
            credentials_path.display()
        )));
    }
    if profile.region.as_deref() != Some(region) {
        return Err(AccessKeyError::Mismatch(format!(
            "the AWS CLI added profile \"{name}\", but its region is {} instead of \
             \"{region}\"; set it with `aws configure set region {region} --profile {name}`",
            profile
                .region
                .as_ref()
                .map_or("missing".to_string(), |r| format!("\"{r}\""))
        )));
    }
    Ok(())
}

#[cfg(test)]
mod validate_tests {
    use super::*;

    const KEY_ID: &str = "AKIAIOSFODNN7EXAMPLE";
    const SECRET: &[u8] = b"wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";

    #[test]
    fn accepts_a_long_term_key() {
        validate("dev", KEY_ID, SECRET, "eu-west-2").unwrap();
        validate("dev", " AKIAIOSFODNN7EXAMPLE\n", b" secret\n", "us-east-1").unwrap();
    }

    #[test]
    fn explains_what_is_wrong() {
        for (name, key_id, secret, region, expected) in [
            ("", KEY_ID, SECRET, "us-east-1", "enter a name"),
            ("a b", KEY_ID, SECRET, "us-east-1", "spaces"),
            ("default", KEY_ID, SECRET, "us-east-1", "reserved"),
            ("dev", "", SECRET, "us-east-1", "enter the access key ID"),
            (
                "dev",
                "ASIAIOSFODNN7EXAMPLE",
                SECRET,
                "us-east-1",
                "session token",
            ),
            (
                "dev",
                "akiaiosfodnn7example",
                SECRET,
                "us-east-1",
                "look like",
            ),
            ("dev", "AKIA123", SECRET, "us-east-1", "look like"),
            ("dev", KEY_ID, b"  ", "us-east-1", "enter the secret"),
            ("dev", KEY_ID, b"abc\ndef", "us-east-1", "line breaks"),
            ("dev", KEY_ID, b"abc def", "us-east-1", "spaces"),
            ("dev", KEY_ID, SECRET, "", "choose a default region"),
            ("dev", KEY_ID, SECRET, "us-east-1\n", "isn't a region"),
        ] {
            let err = validate(name, key_id, secret, region).unwrap_err();
            assert!(err.contains(expected), "{name:?} {key_id:?}: {err}");
        }
    }

    #[test]
    fn secret_is_trimmed_and_redacted() {
        let secret = SecretKey::new(" abc\n".into());
        assert_eq!(secret.as_bytes(), b"abc");
        assert_eq!(format!("{secret:?}"), "SecretKey(redacted)");
        let mut s = String::from("hunter2");
        wipe_string(&mut s);
        assert!(s.is_empty());
    }

    #[test]
    fn shows_the_command() {
        assert_eq!(
            NewAccessKeyProfile::command("dev"),
            "aws configure --profile dev"
        );
        assert_eq!(
            NewAccessKeyProfile::command(""),
            "aws configure --profile NAME"
        );
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const SECRET: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";

    fn new_profile(name: &str) -> NewAccessKeyProfile {
        NewAccessKeyProfile {
            name: name.into(),
            access_key_id: "AKIAIOSFODNN7EXAMPLE".into(),
            secret_access_key: SecretKey::new(format!("{SECRET}\n")),
            region: "eu-west-2".into(),
        }
    }

    /// How the fake CLI behaves.
    #[derive(Clone, Copy)]
    enum Mode {
        /// Writes the profile like the real CLI.
        Works,
        /// Exits with an error, writing nothing.
        Fails,
        /// Writes the keys but not the region.
        SkipsRegion,
    }

    /// A fake `aws configure`: logs its args and file locations, reads four
    /// answers from stdin, and writes the keys to the credentials file and
    /// the region to the config file, as `mode` says.
    fn fake_cli(dir: &Path, mode: Mode) -> (AwsCli, PathBuf) {
        let log = dir.join("calls.log");
        let mode = match mode {
            Mode::Works => "works",
            Mode::Fails => "fails",
            Mode::SkipsRegion => "skips-region",
        };
        let script = format!(
            r#"echo "$* config=$AWS_CONFIG_FILE creds=$AWS_SHARED_CREDENTIALS_FILE" >> "{log}"
read id; read secret; read region; read output
[ "{mode}" = fails ] && {{ echo "aws: [ERROR]: simulated failure" >&2; exit 255; }}
printf '[%s]\naws_access_key_id = %s\naws_secret_access_key = %s\n' "$3" "$id" "$secret" >> "$AWS_SHARED_CREDENTIALS_FILE"
[ "{mode}" = skips-region ] || printf '[profile %s]\nregion = %s\n' "$3" "$region" >> "$AWS_CONFIG_FILE"
[ -z "$output" ] || {{ echo "unexpected output answer" >&2; exit 1; }}
exit 0
"#,
            log = log.display()
        );
        (AwsCli::test_script(dir, &script), log)
    }

    fn files(dir: &Path) -> (PathBuf, PathBuf) {
        let config = dir.join("config");
        std::fs::write(&config, "[profile existing]\nregion = us-east-1\n").unwrap();
        (config, dir.join("credentials"))
    }

    #[test]
    fn pipes_the_keys_to_aws_configure_and_verifies() {
        let dir = tempfile::tempdir().unwrap();
        let (config, creds) = files(dir.path());
        let (cli, log) = fake_cli(dir.path(), Mode::Works);
        cli.create_access_key_profile(&config, Some(&creds), new_profile("dev"))
            .unwrap();

        let calls = std::fs::read_to_string(log).unwrap();
        assert_eq!(
            calls,
            format!(
                "configure --profile dev --no-cli-auto-prompt config={} creds={}\n",
                config.display(),
                creds.display()
            )
        );
        assert!(!calls.contains(SECRET), "secret on the command line");
        assert_eq!(
            std::fs::read_to_string(&creds).unwrap(),
            format!(
                "[dev]\naws_access_key_id = AKIAIOSFODNN7EXAMPLE\naws_secret_access_key = {SECRET}\n"
            )
        );
        assert!(
            std::fs::read_to_string(&config)
                .unwrap()
                .ends_with("[profile dev]\nregion = eu-west-2\n")
        );
    }

    #[test]
    fn refuses_taken_or_invalid_input_without_running_the_cli() {
        let dir = tempfile::tempdir().unwrap();
        let (config, creds) = files(dir.path());
        std::fs::write(&creds, "[keys]\naws_access_key_id = AKIAOTHER\n").unwrap();
        let (cli, log) = fake_cli(dir.path(), Mode::Works);
        let cases = [
            (new_profile("existing"), "already exists"),
            (new_profile("keys"), "already exists"),
            (new_profile("default"), "reserved"),
            (
                NewAccessKeyProfile {
                    region: String::new(),
                    ..new_profile("dev")
                },
                "region",
            ),
        ];
        for (new, expected) in cases {
            let err = cli
                .create_access_key_profile(&config, Some(&creds), new)
                .unwrap_err();
            assert!(err.to_string().contains(expected), "{err}");
        }
        let err = cli
            .create_access_key_profile(&config, None, new_profile("dev"))
            .unwrap_err();
        assert!(matches!(err, AccessKeyError::NoCredentialsPath), "{err}");
        assert!(!log.exists(), "CLI was run");
    }

    #[test]
    fn reports_cli_failure() {
        let dir = tempfile::tempdir().unwrap();
        let (config, creds) = files(dir.path());
        let (cli, _) = fake_cli(dir.path(), Mode::Fails);
        let err = cli
            .create_access_key_profile(&config, Some(&creds), new_profile("dev"))
            .unwrap_err();
        assert!(err.to_string().contains("simulated failure"), "{err}");
        assert!(!creds.exists());
    }

    #[test]
    fn reports_a_missing_region() {
        let dir = tempfile::tempdir().unwrap();
        let (config, creds) = files(dir.path());
        let (cli, _) = fake_cli(dir.path(), Mode::SkipsRegion);
        let err = cli
            .create_access_key_profile(&config, Some(&creds), new_profile("dev"))
            .unwrap_err();
        let text = err.to_string();
        assert!(text.contains("region is missing"), "{text}");
        assert!(!text.contains(SECRET), "{text}");
    }
}

/// Not unix-only: run it by hand on Windows too.
#[cfg(test)]
mod real_cli {
    use super::*;

    /// Checks the real AWS CLI on `PATH` answers its prompts from stdin and
    /// writes the profile, using only temporary files and the AWS example
    /// key. Run after upgrading the CLI (and on Windows by hand):
    /// `cargo test -p lunge-core -- --ignored real_cli`
    #[test]
    #[ignore = "needs the AWS CLI on PATH"]
    fn real_cli_writes_the_profile() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        std::fs::write(&config, "[profile existing]\nregion = us-east-1\n").unwrap();
        let creds = dir.path().join("credentials");
        // create_access_key_profile re-reads the files and fails on any
        // mismatch.
        AwsCli::default()
            .create_access_key_profile(
                &config,
                Some(&creds),
                NewAccessKeyProfile {
                    name: "dev".into(),
                    access_key_id: "AKIAIOSFODNN7EXAMPLE".into(),
                    secret_access_key: SecretKey::new(
                        "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
                    ),
                    region: "eu-west-2".into(),
                },
            )
            .unwrap();
        let text = std::fs::read_to_string(&config).unwrap();
        assert!(text.contains("[profile existing]"), "{text}");
    }
}
