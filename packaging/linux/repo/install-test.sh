#!/usr/bin/env bash
# Installs Lunge from a locally served copy of the package host on a clean
# distro container, the way a user would, with every signature check on:
# apt verifies InRelease; dnf and zypper verify repomd.xml and each package.
# A repository that isn't signed correctly fails here, not on users' machines.
#
#   packaging/linux/repo/install-test.sh IMAGE SITE_DIR BASE_URL VERSION
#   packaging/linux/repo/install-test.sh fedora:45 site https://packages.hightrailstudios.com 0.7.0
#
# SITE_DIR is the host's root: lunge/ from build-repo.sh, plus
# keys/hightrail-packages.asc. BASE_URL is the one build-repo.sh wrote into
# the client config; it's swapped for the local server here. VERSION is the
# version that must end up installed (the newest in the repository).
# Needs Docker and python3.
set -euo pipefail

if [ $# -ne 4 ]; then
  echo "usage: $0 IMAGE SITE_DIR BASE_URL VERSION" >&2
  exit 2
fi
image=$1
site=$(realpath "$2")
base_url=${3%/}
version=$4
port=${PORT:-8765}
local_url="http://127.0.0.1:$port"

[ -f "$site/keys/hightrail-packages.asc" ] || { echo "missing $site/keys/hightrail-packages.asc" >&2; exit 1; }

python3 -m http.server "$port" --bind 127.0.0.1 --directory "$site" >/dev/null 2>&1 &
server=$!
trap 'kill $server 2>/dev/null || true' EXIT
for _ in $(seq 50); do
  python3 -c "import urllib.request; urllib.request.urlopen('$local_url/lunge/lunge.repo')" 2>/dev/null && break
  sleep 0.1
done

echo "::group::lunge $version from the repository on $image"
# Host networking so the container reaches the server on 127.0.0.1. The site
# is mounted only to read the key and client config, as a user would
# download them; packages and metadata come over HTTP.
docker run --rm --network host -v "$site:/site:ro" \
  -e BASE_URL="$base_url" -e LOCAL_URL="$local_url" -e WANT="$version" \
  "$image" bash -euc '
  swap() { sed "s#$BASE_URL#$LOCAL_URL#g" "$1"; }
  if command -v apt-get >/dev/null; then
    export DEBIAN_FRONTEND=noninteractive
    cp /site/keys/hightrail-packages.asc /usr/share/keyrings/
    swap /site/lunge/lunge.sources > /etc/apt/sources.list.d/lunge.sources
    # apt refuses an unsigned or wrongly signed repository; make sure that
    # surfaces as a failure rather than a warning.
    out=$(apt-get update 2>&1) || { echo "$out"; exit 1; }
    echo "$out" | grep -F "$LOCAL_URL" || { echo "$out"; echo "lunge repository not fetched" >&2; exit 1; }
    if echo "$out" | grep -Ei "^(W|E):"; then echo "apt warned or failed" >&2; exit 1; fi
    apt-get install -y -qq --no-install-recommends lunge >/dev/null
    got=$(dpkg-query -W -f "\${Version}" lunge)
    remove() { apt-get remove -y -qq lunge >/dev/null; }
  elif command -v dnf >/dev/null; then
    swap /site/lunge/lunge.repo > /etc/yum.repos.d/lunge.repo
    # -y also accepts the key from gpgkey=, as a user confirming the
    # fingerprint would; gpgcheck and repo_gpgcheck stay on.
    dnf install -y -q lunge
    got=$(rpm -q --qf "%{VERSION}-%{RELEASE}" lunge)
    rpm -q --qf "%|DSAHEADER?{%{DSAHEADER:pgpsig}}:{%{RSAHEADER:pgpsig}}|\n" lunge
    remove() { dnf remove -y -q lunge; }
  elif command -v zypper >/dev/null; then
    swap /site/lunge/lunge.repo > /tmp/lunge.repo
    zypper --non-interactive --quiet addrepo /tmp/lunge.repo
    zypper --non-interactive --quiet --gpg-auto-import-keys refresh lunge
    # No --allow-unsigned-rpm: the package signature must verify.
    zypper --non-interactive --quiet install lunge
    got=$(rpm -q --qf "%{VERSION}-%{RELEASE}" lunge)
    remove() { zypper --non-interactive --quiet remove lunge; }
  else
    echo "no supported package manager in this image" >&2
    exit 1
  fi
  . /etc/os-release
  echo "installed lunge $got on $PRETTY_NAME"
  case "$got" in "$WANT"-*) ;; *) echo "expected lunge $WANT, got $got" >&2; exit 1 ;; esac
  [ -x /usr/bin/lunge ] || { echo "/usr/bin/lunge missing" >&2; exit 1; }
  remove
  [ ! -e /usr/bin/lunge ] || { echo "/usr/bin/lunge left behind" >&2; exit 1; }
  echo "uninstalled cleanly"
'
echo "::endgroup::"
