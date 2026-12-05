#!/usr/bin/env bash
# Signs .rpm files in place with the repository signing key, so dnf and
# zypper can install them with gpgcheck=1. Run it once, before the GitHub
# Release is created: signing embeds a timestamp, so signing again produces
# a different file and the release asset, SHA256SUMS, and the repository
# would stop matching.
#
#   SIGNING_KEY=<fingerprint> packaging/linux/repo/sign-rpms.sh FILE.rpm...
#
# The key must be in GNUPGHOME without a passphrase. Needs rpmsign (the
# `rpm` package on Debian/Ubuntu) and gpg.
set -euo pipefail

if [ $# -eq 0 ]; then
  echo "usage: SIGNING_KEY=<fingerprint> $0 FILE.rpm..." >&2
  exit 2
fi
: "${SIGNING_KEY:?set SIGNING_KEY to the signing key fingerprint}"

# Debian and Ubuntu's rpm looks for a `gpg2` binary that gnupg no longer ships.
gpg_bin=$(command -v gpg)

for f in "$@"; do
  # SHA-256 digest: Fedora's and RHEL 10's rpm reject SHA-1 signatures.
  rpmsign --addsign \
    --define "__gpg $gpg_bin" \
    --define "_gpg_name ${SIGNING_KEY}!" \
    --define "_gpg_digest_algo sha256" \
    "$f"
  # RSA signatures land in RSAHEADER, EdDSA and DSA ones in DSAHEADER.
  sig=$(rpm -qp --nosignature --qf '%|DSAHEADER?{%{DSAHEADER:pgpsig}}:{%|RSAHEADER?{%{RSAHEADER:pgpsig}}:{(none)}|}|' "$f")
  echo "$(basename "$f"): $sig"
  [ "$sig" != "(none)" ] || { echo "rpmsign left $(basename "$f") unsigned" >&2; exit 1; }
done
