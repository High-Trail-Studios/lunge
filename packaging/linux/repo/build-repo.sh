#!/usr/bin/env bash
# Builds Lunge's signed apt and rpm-md repositories from a directory of
# .deb and .rpm files. Stateless: the whole tree is regenerated every time,
# so the repositories are a build artifact of the GitHub Release assets.
#
#   SIGNING_KEY=<fingerprint> packaging/linux/repo/build-repo.sh PKG_DIR OUT_DIR BASE_URL
#   SIGNING_KEY=ABCD...1234 packaging/linux/repo/build-repo.sh dist/pkgs site https://packages.hightrailstudios.com
#
# Writes OUT_DIR/lunge/:
#   deb/pool/main/*.deb                         packages (immutable)
#   deb/dists/stable/main/binary-amd64/         Packages, Packages.gz, by-hash/SHA256/<hash>
#   deb/dists/stable/{Release,Release.gpg,InRelease}
#   rpm/*.rpm                                   packages, already signed (sign-rpms.sh)
#   rpm/repodata/<hash>-*.xml.gz, repomd.xml, repomd.xml.asc
#   lunge.sources, lunge.repo                   client config for apt, dnf/zypper
#
# SIGNING_KEY is the signing (sub)key's fingerprint, already in GNUPGHOME
# without a passphrase. No Valid-Until in Release: an expiry there would turn
# a missed publish into an outage. Needs apt-ftparchive (apt-utils),
# createrepo_c, rpm, gpg.
set -euo pipefail

if [ $# -ne 3 ]; then
  echo "usage: SIGNING_KEY=<fingerprint> $0 PKG_DIR OUT_DIR BASE_URL" >&2
  exit 2
fi
pkg_dir=$(realpath "$1")
out_dir=$2
base_url=${3%/}
: "${SIGNING_KEY:?set SIGNING_KEY to the signing key fingerprint}"

# The org key's public half, published by the owner (not CI) under /keys/.
key_name=hightrail-packages.asc

shopt -s nullglob
debs=("$pkg_dir"/*.deb)
rpms=("$pkg_dir"/*.rpm)
shopt -u nullglob
[ ${#debs[@]} -gt 0 ] || { echo "no .deb files in $pkg_dir" >&2; exit 1; }
[ ${#rpms[@]} -gt 0 ] || { echo "no .rpm files in $pkg_dir" >&2; exit 1; }

# `!` pins the exact (sub)key rather than letting gpg pick one.
gpg_sign=(gpg --batch --yes --local-user "${SIGNING_KEY}!" --digest-algo SHA256)

root="$out_dir/lunge"
rm -rf "$root"
mkdir -p "$root"

# --- apt -------------------------------------------------------------------

deb="$root/deb"
bin=dists/stable/main/binary-amd64
mkdir -p "$deb/pool/main" "$deb/$bin"
cp "${debs[@]}" "$deb/pool/main/"
(
  cd "$deb"
  apt-ftparchive packages pool/main > "$bin/Packages"
  gzip -9kn "$bin/Packages"

  # Written outside dists/stable, or apt-ftparchive would hash the
  # half-written Release into itself.
  # SHA-256 only: apt fetches by-hash with the strongest hash Release lists,
  # so listing just one keeps by-hash/SHA256/ the only copy it asks for.
  apt-ftparchive \
    -o APT::FTPArchive::Release::MD5=false \
    -o APT::FTPArchive::Release::SHA1=false \
    -o APT::FTPArchive::Release::SHA512=false \
    -o APT::FTPArchive::Release::Origin="High Trail Studios" \
    -o APT::FTPArchive::Release::Label="Lunge" \
    -o APT::FTPArchive::Release::Suite="stable" \
    -o APT::FTPArchive::Release::Codename="stable" \
    -o APT::FTPArchive::Release::Architectures="amd64" \
    -o APT::FTPArchive::Release::Components="main" \
    -o APT::FTPArchive::Release::Description="Lunge, a desktop GUI for AWS SSO sessions" \
    release dists/stable > ../Release.tmp
  # Acquire-By-Hash: apt fetches indexes by their hash, so a CDN can never
  # pair a new InRelease with a cached old Packages ("Hash Sum mismatch").
  sed '/^SHA256:/i Acquire-By-Hash: yes' ../Release.tmp > dists/stable/Release
  rm ../Release.tmp
  grep -q '^Acquire-By-Hash: yes$' dists/stable/Release
  if grep -Eq '^(MD5Sum|SHA1|SHA512):' dists/stable/Release; then
    echo "Release lists hashes other than SHA256" >&2
    exit 1
  fi

  # After Release, so the by-hash copies aren't listed in it themselves.
  mkdir -p "$bin/by-hash/SHA256"
  for f in "$bin/Packages" "$bin/Packages.gz"; do
    cp "$f" "$bin/by-hash/SHA256/$(sha256sum "$f" | cut -d' ' -f1)"
  done
)
"${gpg_sign[@]}" --clearsign -o "$deb/dists/stable/InRelease" "$deb/dists/stable/Release"
"${gpg_sign[@]}" --armor --detach-sign -o "$deb/dists/stable/Release.gpg" "$deb/dists/stable/Release"

# --- rpm -------------------------------------------------------------------

rpm_dir="$root/rpm"
mkdir -p "$rpm_dir"
for f in "${rpms[@]}"; do
  # Every package must already carry a signature (gpgcheck=1). Signing here
  # would change the file and break the match with the release's SHA256SUMS.
  # RSA signatures land in RSAHEADER, EdDSA and DSA ones in DSAHEADER.
  sig=$(rpm -qp --nosignature --qf '%|DSAHEADER?{%{DSAHEADER:pgpsig}}:{%|RSAHEADER?{%{RSAHEADER:pgpsig}}:{(none)}|}|' "$f" 2>/dev/null)
  if [ -z "$sig" ] || [ "$sig" = "(none)" ]; then
    echo "$(basename "$f") is not signed; run sign-rpms.sh before the release is created" >&2
    exit 1
  fi
  cp "$f" "$rpm_dir/"
done
# SHA-256 (Fedora's rpm rejects SHA-1) and gzip, which every dnf and zypper
# in the supported range reads. Metadata file names carry their hash, so
# only repomd.xml changes name-for-name between publishes.
createrepo_c --quiet --checksum sha256 --general-compress-type gz "$rpm_dir"
"${gpg_sign[@]}" --armor --detach-sign -o "$rpm_dir/repodata/repomd.xml.asc" "$rpm_dir/repodata/repomd.xml"

# --- client config ---------------------------------------------------------

# deb822 source, trusting the key for this repository only (never apt-key or
# trusted.gpg.d, which would trust it for every repository on the machine).
cat > "$root/lunge.sources" <<EOF
Types: deb
URIs: $base_url/lunge/deb
Suites: stable
Components: main
Architectures: amd64
Signed-By: /usr/share/keyrings/$key_name
EOF

# Read by dnf and by zypper (`zypper addrepo <url>`).
cat > "$root/lunge.repo" <<EOF
[lunge]
name=Lunge
baseurl=$base_url/lunge/rpm
enabled=1
gpgcheck=1
repo_gpgcheck=1
gpgkey=$base_url/keys/$key_name
EOF

echo "built $root:"
(cd "$root" && find . -type f | sort)
