# Lunge — project notes for AI assistants

Lunge is a desktop GUI over the AWS CLI for AWS SSO sessions: list sessions,
show live/expired state, re-login in one click. Opening the console for a role
is planned (BRI-171 to BRI-173), not built.
It also lists access-key ("single account") profiles and can add one through
the CLI; signing in with them isn't built yet.
(Briefly called "Luge" during planning; the name is Lunge everywhere now.)

## Invariant: no credential custody

Lunge never stores, encrypts, or persists credentials or tokens. The AWS CLI
owns all token persistence. Lunge only reads `~/.aws/config`,
`~/.aws/sso/cache/`, and profile names in `~/.aws/credentials`, and shells
out to the `aws` CLI to act. It never writes the cache or credentials file.

**Prefer the CLI (owner rule).** Lunge should use the AWS CLI for anything
the CLI can do, and touch AWS files directly only when the CLI has no way.
The one direct write today is renaming an SSO profile (`lunge_core::rename`;
the CLI has no rename): it changes only the `[profile NAME]` header line,
previews first, backs up, writes atomically, re-parses to verify, and
refuses files containing access keys. Don't add other direct writes without
the owner's say-so.

Two in-memory exceptions, both owner-approved:

- **Console federation:** short-lived role credentials are held in memory only
  for the federation HTTP call and are never written to disk, logged, or
  cached.
- **Listing accounts and roles** (`lunge_core::accounts`): the AWS CLI's
  `aws sso list-accounts`/`list-account-roles` accept the access token only on
  the command line (visible via `ps`) or from a file on disk, not stdin, so
  Lunge calls the same SSO portal endpoints itself. The token is read only
  from a Live session (`cache::read_access_token`, crate-private), kept in a
  zeroing, redacted `Secret`, and sent only in the request header to
  `portal.sso.<region>.amazonaws.com`. Nothing else may call
  `read_access_token`. The fetched account list stays in memory too.
- Creating a profile for a listed account goes through the CLI
  (`aws configure set`, `lunge_core::profiles`), not a direct file write.
  So does changing a profile's default region from the account table
  (`AwsCli::set_profile_region`, owner decision 2026-11-21). It checks the
  profile exists first, because `aws configure set --profile X` silently
  creates X if it doesn't.
- Adding an SSO session goes through the CLI too (`lunge_core::sessions`,
  owner decision): `aws configure set KEY VALUE --sso-session NAME` (AWS
  CLI 2.34.22+) for `sso_start_url`, `sso_region`,
  `sso_registration_scopes`, in that order. If the CLI rejects
  `--sso-session` as unknown, macOS/Linux fall back to piping the four
  answers into `aws configure sso-session`'s prompts; Windows can't (the
  CLI's prompt_toolkit reads the console, not stdin, and fails with "No
  Windows console found"), so it asks the user to update the CLI. Taken
  names and answers containing line breaks are refused first, a failure
  after the first key reports which keys landed, and the block is re-read
  afterwards to check the answers landed in the right keys. Don't replace
  this with a direct write without the owner's say-so.

- **Adding an access-key profile** (`lunge_core::access_keys`, owner
  decision 2026-12-07): the user types a profile name, access key ID,
  secret, and region; Lunge runs `aws configure --profile NAME` and pipes
  the four prompt answers (key ID, secret, region, empty output) to its
  stdin, so the CLI writes `~/.aws/credentials` and `~/.aws/config`. The
  keys are in Lunge's memory only until piped: never on a command line
  (`aws configure set aws_secret_access_key …` would expose it via `ps`),
  never in a temp file (`aws configure import` needs one), never logged.
  The secret is a masked egui field, moved into a zeroing `SecretKey` on
  Save; the field and its `TextEditState` (whose undo history holds the
  plain text) are dropped on Save and when leaving the pane. Taken names
  are refused first (`aws configure --profile X` overwrites an existing
  X), `AWS_*` credential/region env vars are cleared for the child, and
  the files are re-read afterwards (values masked) to check the keys are
  in the credentials file and the region landed. `ASIA` (temporary) keys
  are refused: no session-token field. Tested against CLI 2.36.48 on
  Linux; the CLI reads these prompts with plain `input()`, so Windows
  should work too, but run the ignored `real_cli` test there to confirm.

- **Lunge's own settings** (`lunge_core::settings`, owner decision
  2026-11-28): options that mean nothing to the AWS CLI (a session's
  default region for new profiles, excluded regions, account environment
  tags) live in Lunge's own JSON file, never as extra keys in
  `~/.aws/config`. Lunge
  touches `~/.aws` only through the CLI (plus the rename above). The file
  is `~/.config/lunge/settings.json` (or `$XDG_CONFIG_HOME/lunge/`) on
  Linux, `~/Library/Application Support/lunge/settings.json` on macOS,
  `%APPDATA%\lunge\config\settings.json` on Windows. It holds session
  names, account IDs, region codes, and tag names, never credentials.
  `settings::update` re-reads before every write, writes atomically (through
  symlinks, 0600 on Unix), and refuses to overwrite a file it can't parse or
  that a newer Lunge wrote (`version`, `deny_unknown_fields`): a broken file
  makes settings read-only, with the reason shown. Bump `VERSION` when the
  format changes incompatibly.

Comment this invariant at every point the code touches credential state. Any
change that would weaken it needs an explicit decision from the owner.

### Decided details

- **Reading the SSO cache:** cache files contain `accessToken`,
  `refreshToken`, and `clientSecret`. For session state, deserialize only the
  non-secret fields (e.g. `startUrl`, `region`, `expiresAt`); the secret
  fields are `IgnoredAny`. The only exception is `read_access_token` for
  account listing (above); `refreshToken` and `clientSecret` are never
  loaded.
- **Session state is not just `expiresAt`:** with `sso-session` configs the
  access token lasts about an hour and the CLI silently refreshes it using the
  refresh token. An expired access token with a refresh token present is not
  the same as a dead session; model that distinction rather than reporting it
  as "expired".
- **Access-key profiles:** credentials stay in the CLI's own files
  (`~/.aws/credentials`, or `~/.aws/config`); Lunge never keeps its own copy
  (owner decision). The INI parser replaces values of `aws_access_key_id`,
  `aws_secret_access_key`, `aws_session_token`, and `aws_security_token` with
  a marker as it reads them, and parse errors never quote file content.
  Future sign-in for these profiles must also go through the CLI.
- **Role credentials for federation:** use
  `aws configure export-credentials --profile <name>` (output read from
  stdout, held in memory). Never use `aws sso get-role-credentials
  --access-token ...`: it puts the token on the command line, visible to other
  users via `ps`.

## Structure

- `crates/lunge-core`: library. Config parsing, session state, SSO login,
  console federation (planned). Must never depend on egui or any GUI crate.
  Unit-test logic here.
- `crates/lunge-gui`: the `lunge` binary. A thin egui front end; no business
  logic.
- Keep the provider boundary clean (AWS today). The sidebar is a provider
  accordion with only AWS in it; don't add Azure/GCP placeholders or a
  provider abstraction until a second provider is actually being built.
- No AWS logo (trademark); the AWS header uses text plus a generic orange.
- Brand: the master logo is `assets/brand/logo.png` (drawn on navy
  `#141B35`). The toolbar uses a derived copy,
  `crates/lunge-gui/assets/logo-toolbar.png` (cropped, tagline removed, 128px
  tall); regenerate it from the master rather than editing it. The header bar
  is brand navy in both themes so the logo sits on its own background.
- App icon: `assets/brand/make_icon.py` (Pillow) builds it from
  `assets/brand/logo_transparent_notext.png`: the logo on a brand-navy
  rounded square on Apple's icon grid. It writes `assets/brand/icon-1024.png`
  (master, for a future `.app`) and `crates/lunge-gui/assets/icon.png` (512px,
  built into the binary as the Dock/window icon) and `icon-256.png` (Linux
  hicolor). Rerun the script rather than editing the outputs.
- Transparent logos: `assets/brand/logo_transparent_black.png` and
  `_white.png` ("Lun" in black or white) are kept as supplied. They carry a
  baked-in ~1px dark outline that shows on light backgrounds, so the README
  uses edge-cleaned, 1200px-wide copies in `assets/brand/readme/`
  (`logo-on-light.png`, `logo-on-dark.png`), switched by a `<picture>`
  element on the reader's light/dark preference.

## Scope (v1)

AWS SSO sessions, plus listing and adding access-key profiles (sign-in,
editing, and rotation for those are deferred). No SAML or role-chaining
session types. No config editing beyond the profile rename, CLI-driven
creation of sessions and profiles (SSO and access-key), and setting a profile's region through the CLI (no editing or
deleting sessions), credential routing, or general-purpose engine. Lunge's
own per-session settings (default region for new profiles, excluded regions,
account tags) are in its settings file, not the AWS config.

## Not a fork

Original code, name, and visual identity. Mimic Leapp's workflow, never its
pixels, names, logos, icons, strings, or layout.

## Conventions

- Targets: macOS, Linux, and Windows x86_64 (owner decision 2026-11-21).
  Spawn the CLI only through `AwsCli::command()`, which hides the console
  window on Windows. Windows ships as a portable, unsigned zip for now
  (owner decision); code signing and Windows ARM64 are deferred.
- Preferences: eframe `persistence` saves only the `Prefs` struct (zoom,
  theme, CLI drawer open) and window geometry; `persist_egui_memory` is off so no UI state
  derived from AWS files reaches disk. Never put AWS data in `Prefs`;
  anything keyed by sessions or accounts goes in Lunge's settings file
  (`lunge_core::settings`, above), which the user can see, edit, and delete.
- Pop-ups all go through `popup::show` (draggable navy title bar, border,
  Escape or a click outside closes), so they look and behave alike. One that
  changes AWS files says what it will do first: the CLI commands, or, where
  the CLI has none (rename), the steps Lunge takes itself. Never show a
  command Lunge doesn't run.
- Account tags are a fixed set (`settings::Tag`), stored by name, with
  per-theme colors in `style::tag_color`; always shown with a text badge.
  They're set from the account table's Tag column (click the badge or
  "+ Tag"), not right-click or the Settings modal. Don't add a free color
  picker. User-defined tags are a possible future direction, left out of v1
  (2026-11-28): they bring back picking colors, plus renaming and deleting
  tags that are in use.
- Renderer: eframe with `glow`, not the default `wgpu` (smaller binary and
  build), except on Windows, which uses `wgpu` (owner decision 2026-11-21):
  glow needs a real OpenGL driver, which Windows VMs, RDP/VDI sessions and
  CI runners often lack, while wgpu's DX12 backend falls back to WARP.
  Revisit only with a concrete reason.
- Toolchain pinned in `rust-toolchain.toml`; dependencies locked in
  `Cargo.lock`; CI actions pinned by commit SHA.
- Linux glibc floor is 2.35 (owner decision 2026-11-22). CI's
  `package-linux` job builds the `.deb`/`.rpm` inside a digest-pinned
  `ubuntu:22.04` container (not the `ubuntu-22.04` runner label, which
  GitHub will retire) and fails if the binary needs a newer glibc. That
  covers Ubuntu 22.04+ and derivatives (Mint 21+, Pop!_OS 22.04+, Zorin
  17+, elementary 7+), Debian 12+/LMDE 6+, Fedora, openSUSE Leap 16 and
  Tumbleweed, and RHEL 10; RHEL/Rocky 9 (2.34) and SLE 15 are out.
  `smoke-test-linux` installs and launches each build on Ubuntu 22.04 and
  24.04, Debian 13, Fedora, and openSUSE Leap 16 via
  `packaging/linux/smoke-test.sh` (runnable locally with Docker). The
  README's distro list must match what that job tests; derivatives and
  RHEL are described as expected to work, not tested. Raising the floor
  drops distros, so it needs the owner's say-so.
- Before committing: `cargo fmt --all`,
  `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`.
- Releasing: bump the version in the PR itself, as its last commit once
  it's ready to merge, not in a separate commit pushed to `main`. Change
  `version` under `[workspace.package]` in `Cargo.toml` and the
  `lunge-core` dependency's `version` beside it, run `cargo check` so
  `Cargo.lock` follows (CI uses `--locked`), and commit as "Release
  vX.Y.Z". Merging the PR is the push to `main`; when CI passes for it,
  the Release workflow builds the macOS binary and the Windows zip, takes
  CI's tested `.deb`/`.rpm`, signs the `.rpm`, and publishes tag `vX.Y.Z`
  with all four plus `SHA256SUMS`, then `publish-repo.yml` rebuilds and
  uploads the apt/dnf repos. A merge without a version bump doesn't
  release: the bump is the "ready for users" switch (every release lands
  on users' machines through the repos). To hold a change back, merge it
  without a bump; it ships with the next PR that has one.
- Work is tracked in Linear (project P-BRI-10); M0–M4 milestones, tickets
  from BRI-160 on.

## Linux package repositories (BRI-191)

Goal: `apt install lunge` / `dnf install lunge` / `zypper install lunge`
from our own signed repos at `https://packages.hightrailstudios.com`, so
Linux users get updates with the rest of their system. v0.7.0 is the first
release published this way.

Built (in this repo, `packaging/linux/repo/`):

- `sign-rpms.sh` signs the `.rpm` (SHA-256 digest) in Release's `publish`
  job, before the GitHub Release exists, so the release asset,
  `SHA256SUMS`, and the repo all carry the same file. Never re-sign: rpmsign
  embeds a timestamp. The `.deb` isn't signed itself; the signed `InRelease`
  covers it.
- `fetch-releases.sh` + `build-repo.sh`: the repo is a build artifact,
  regenerated statelessly from the `.deb`/`.rpm` assets of every release
  from `FIRST_SIGNED_VERSION` (0.7.0) on, checked against `SHA256SUMS`.
  Earlier releases stay out: their unsigned `.rpm` would fail `gpgcheck=1`.
  apt: `apt-ftparchive`, suite `stable`, `Release` lists SHA-256 only with
  `Acquire-By-Hash: yes` (apt fetches by-hash with the strongest listed
  hash, so listing more would bypass `by-hash/SHA256/`). rpm-md:
  `createrepo_c` (SHA-256, gzip, hash-named metadata) plus
  `repomd.xml.asc`. Also writes the client config, `lunge.sources` (deb822,
  `Signed-By: /usr/share/keyrings/hightrail-packages.asc`) and `lunge.repo`
  (`gpgcheck=1`, `repo_gpgcheck=1`; zypper reads it too). Never `apt-key`
  or `trusted.gpg.d`.
- `install-test.sh` serves the tree on 127.0.0.1 and installs from it on a
  clean container with every signature check on. CI's `repo-test-linux`
  does this on every change with `test-key.sh`'s throwaway key (offline
  primary + signing subkey, like the real one) on Ubuntu 22.04, Debian 13,
  Fedora, and openSUSE Leap 16; `publish-repo.yml` repeats it with the real
  key before uploading. Tested 2026-12-05: RSA 4096 and Ed25519 both
  install on all four, and tampered `InRelease`/`repomd.xml` are refused.
  The test key is Ed25519 by default, matching the real one.
- `publish.sh` uploads in order: packages, then hash-named indexes
  (immutable, `max-age` a year), then plain `Packages`, then signed
  metadata (5 minutes), then client config; then invalidates only those
  short-lived paths and waits. It never deletes, so a client holding the
  previous metadata can finish; old files stay.
- `.github/workflows/publish-repo.yml` runs after each release
  (`release.yml` calls it) or by hand to rebuild from scratch, in the
  `release` GitHub environment (main only): secret `PACKAGES_SIGNING_KEY`
  (armored `--export-secret-subkeys` of the signing subkey, no passphrase),
  variables `PACKAGES_SIGNING_FINGERPRINT` (the subkey's),
  `PACKAGES_ROLE_ARN`, `PACKAGES_REGION`, `PACKAGES_BUCKET`,
  `PACKAGES_DISTRIBUTION_ID`. `import-key.sh` warns 30 days before the
  subkey expires.

Infra (`terraform-environments/accounts/hightrail-prod/lunge_repo`, applied
2026-12-05): the org-wide host, separate from the website's bucket so a
site deploy can never touch the repos. `terraform-aws-static-website`
(private bucket, OAC, CloudFront, no function, no versioning,
`force_destroy` since contents are rebuildable); the ACM certificate and
DNS records are made in that root because the zone is in the `common`
account (second provider) and the module only does same-account Route 53.
Caching follows each object's `Cache-Control` (managed CachingOptimized).
Role `lunge-package-publish`: GitHub OIDC, trusts only
`repo:High-Trail-Studios/lunge:environment:release`; `s3:ListBucket`
limited to `lunge/`, `s3:PutObject` on `lunge/*`, invalidations on that
distribution; no delete, no get. Each tool owns a prefix (`/lunge/deb/`,
`/lunge/rpm/`); the public key is `/keys/hightrail-packages.asc`, uploaded
by the owner, never CI.

- **Key expiry is an outage.** When the subkey expires, every user's
  `apt update`/`dnf` fails until they fetch the new public key. Track the
  expiry date and rotate well ahead of it.
- The key's fingerprint is published on the website and in the README, not
  only next to the key.
- **Key algorithm: Ed25519** (owner decision 2026-12-05), for the primary and
  the signing subkey. Ed25519 `.rpm` signatures sit in `DSAHEADER`, not
  `RSAHEADER`; the scripts' signature checks read both.

Open decisions (owner): whether the key is a High Trail org key (the file name
assumes so) or Lunge-only; whether the `.deb`/`.rpm` themselves install
the repo config and keyring (the "download once, then updates arrive"
pattern, which also rotates the key for users automatically).

Flatpak (BRI-189) is not part of this. Self-hosting an OSTree repo on S3
is possible but fiddly; Flathub is the usual route and gives the real
one-click install in GNOME Software/KDE Discover. Either way the sandbox
conflicts with how Lunge works (it runs the host's `aws` CLI and reads
`~/.aws`), which needs host-command and filesystem permissions that
Flathub reviewers question. Work that out before promising Flatpak.
