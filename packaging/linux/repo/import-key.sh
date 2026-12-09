#!/usr/bin/env bash
# Imports the repository signing subkey from the PACKAGES_SIGNING_KEY
# environment variable (an ASCII-armored `gpg --export-secret-subkeys` of the
# signing subkey only, no passphrase) into a fresh GNUPGHOME, and checks that
# it holds a usable secret key for SIGNING_KEY. CI only; the primary key
# stays offline with the owner.
#
#   SIGNING_KEY=<fingerprint> packaging/linux/repo/import-key.sh GNUPGHOME
set -euo pipefail

if [ $# -ne 1 ]; then
  echo "usage: SIGNING_KEY=<fingerprint> PACKAGES_SIGNING_KEY=<armored key> $0 GNUPGHOME" >&2
  exit 2
fi
home=$1
: "${SIGNING_KEY:?set SIGNING_KEY (the release environment's PACKAGES_SIGNING_FINGERPRINT variable)}"
: "${PACKAGES_SIGNING_KEY:?set PACKAGES_SIGNING_KEY (the release environment's secret)}"

install -d -m 700 "$home"
printf '%s\n' "$PACKAGES_SIGNING_KEY" | gpg --homedir "$home" --batch --quiet --import

# Fail now, not halfway through signing, if the subkey is missing, expired
# or not the one the variable names. Prints only public key details.
gpg --homedir "$home" --list-secret-keys --with-subkey-fingerprints "${SIGNING_KEY}!" >/dev/null ||
  { echo "no secret key for $SIGNING_KEY in PACKAGES_SIGNING_KEY" >&2; exit 1; }
# CI signs unattended, so the subkey must work without a passphrase. A
# throwaway signature proves it now, before anything is built.
echo test | gpg --homedir "$home" --batch --quiet --pinentry-mode loopback --passphrase '' \
  --local-user "${SIGNING_KEY}!" --sign -o /dev/null ||
  { echo "PACKAGES_SIGNING_KEY can't sign without a passphrase; export the subkey with its passphrase removed" >&2; exit 1; }
expiry=$(gpg --homedir "$home" --list-keys --with-colons "${SIGNING_KEY}!" |
  awk -F: -v fpr="$SIGNING_KEY" '$1 == "sub" { e = $7 } $1 == "fpr" && $10 == fpr { print e }')
if [ -n "$expiry" ]; then
  echo "signing subkey $SIGNING_KEY expires $(date -u -d "@$expiry" +%F)"
  # Users' apt and dnf start failing the day it expires; warn a month ahead.
  if [ "$expiry" -lt $(($(date +%s) + 30 * 86400)) ]; then
    echo "::warning::The package signing subkey expires within 30 days ($(date -u -d "@$expiry" +%F)). Extend or rotate it."
  fi
fi
