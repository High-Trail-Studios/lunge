#!/usr/bin/env bash
# Makes a throwaway signing key shaped like the real one, for CI and local
# tests: a certify-only primary key with a signing subkey, then only the
# subkey's secret imported into a fresh GNUPGHOME, the way CI holds the real
# key (the primary stays offline). Prints the signing subkey's fingerprint.
#
#   SIGNING_KEY=$(packaging/linux/repo/test-key.sh GNUPGHOME)
#
# KEY_ALGO picks the algorithm (default rsa4096; try ed25519 to see whether
# every supported distro accepts it). The key expires in a day.
set -euo pipefail

if [ $# -ne 1 ]; then
  echo "usage: $0 GNUPGHOME" >&2
  exit 2
fi
home=$1
algo=${KEY_ALGO:-rsa4096}
[ ! -e "$home" ] || { echo "$home already exists" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
chmod 700 "$work"
g() { gpg --homedir "$work" --batch --quiet --passphrase '' --pinentry-mode loopback "$@"; }

g --quick-gen-key "Lunge repository test key (throwaway) <test@invalid>" "$algo" cert 1d
primary=$(g --list-keys --with-colons | awk -F: '$1 == "fpr" { print $10; exit }')
g --quick-add-key "$primary" "$algo" sign 1d
sub=$(g --list-keys --with-colons "$primary" | awk -F: '$1 == "fpr" { n++ } $1 == "fpr" && n == 2 { print $10 }')

install -d -m 700 "$home"
g --export-secret-subkeys "${sub}!" | gpg --homedir "$home" --batch --quiet --import
echo "$sub"
