#!/usr/bin/env bash
# Downloads the .deb and .rpm assets of every published GitHub Release from
# FIRST_VERSION on, checked against each release's SHA256SUMS. These are the
# input to build-repo.sh, so the repositories can always be rebuilt from the
# releases alone.
#
#   packaging/linux/repo/fetch-releases.sh DEST FIRST_VERSION
#   packaging/linux/repo/fetch-releases.sh dist/pkgs 0.7.0
#
# FIRST_VERSION is the first release whose .rpm is signed. Earlier releases
# stay on GitHub but out of the repositories: their unsigned .rpm would fail
# gpgcheck, and re-signing it would no longer match its SHA256SUMS.
# Needs gh (GH_TOKEN, GH_REPO) and sha256sum.
set -euo pipefail

if [ $# -ne 2 ]; then
  echo "usage: $0 DEST FIRST_VERSION" >&2
  exit 2
fi
dest=$1
first=$2
mkdir -p "$dest"

at_least() { [ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -1)" = "$2" ]; }

tags=$(gh release list --limit 1000 --exclude-drafts --json tagName --jq '.[].tagName')
count=0
for tag in $tags; do
  version=${tag#v}
  at_least "$version" "$first" || continue
  tmp=$(mktemp -d)
  gh release download "$tag" --dir "$tmp" --pattern '*.deb' --pattern '*.rpm' --pattern SHA256SUMS
  (cd "$tmp" && sha256sum --check --ignore-missing --quiet SHA256SUMS)
  n=$(find "$tmp" -maxdepth 1 \( -name '*.deb' -o -name '*.rpm' \) | wc -l)
  [ "$n" -ge 2 ] || { echo "$tag has no .deb/.rpm pair" >&2; exit 1; }
  mv "$tmp"/*.deb "$tmp"/*.rpm "$dest/"
  rm -rf "$tmp"
  echo "$tag: $n packages"
  count=$((count + 1))
done
[ "$count" -gt 0 ] || { echo "no releases at or after $first" >&2; exit 1; }
