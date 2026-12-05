#!/usr/bin/env bash
# Uploads the repositories from build-repo.sh to the package host and
# refreshes CloudFront, in an order that never lets a client see metadata
# pointing at a file that isn't there yet:
#
#   1. packages (.deb, .rpm)                         immutable, cached a year
#   2. hash-named indexes (apt by-hash, rpm repodata) immutable, cached a year
#   3. plain Packages files, for apt without by-hash  5 minutes
#   4. signed metadata: Release, Release.gpg, InRelease, repomd.xml.asc, repomd.xml
#   5. client config (lunge.sources, lunge.repo)
#   6. invalidate only the paths from steps 3-5, and wait for it
#
# Nothing is deleted: old packages and old hash-named indexes stay, so a
# client holding the previous metadata can still finish its update. That's
# also why the publish role has no s3:DeleteObject.
#
#   packaging/linux/repo/publish.sh OUT_DIR BUCKET DISTRIBUTION_ID
#
# Needs the aws CLI with credentials for the publish role.
set -euo pipefail

if [ $# -ne 3 ]; then
  echo "usage: $0 OUT_DIR BUCKET DISTRIBUTION_ID" >&2
  exit 2
fi
root="$1/lunge"
bucket=$2
distribution=$3
dest="s3://$bucket/lunge"

immutable="public, max-age=31536000, immutable"
short="public, max-age=300"

[ -f "$root/deb/dists/stable/InRelease" ] && [ -f "$root/rpm/repodata/repomd.xml.asc" ] ||
  { echo "$root doesn't look like build-repo.sh output" >&2; exit 1; }

# Same name means same content for these, so size is enough to skip a file
# that's already there (mtimes change on every rebuild).
sync_immutable() { aws s3 sync "$@" --size-only --no-progress --cache-control "$immutable"; }
put_short() { aws s3 cp "$1" "$2" --no-progress --cache-control "$short"; }

bin=dists/stable/main/binary-amd64

# 1. packages
sync_immutable "$root/deb/pool" "$dest/deb/pool"
sync_immutable "$root/rpm" "$dest/rpm" --exclude '*' --include '*.rpm'

# 2. hash-named indexes
sync_immutable "$root/deb/$bin/by-hash" "$dest/deb/$bin/by-hash"
sync_immutable "$root/rpm/repodata" "$dest/rpm/repodata" --exclude 'repomd.xml*'

# 3. plain apt indexes
put_short "$root/deb/$bin/Packages" "$dest/deb/$bin/Packages"
put_short "$root/deb/$bin/Packages.gz" "$dest/deb/$bin/Packages.gz"

# 4. signed metadata, InRelease and repomd.xml last of their kind
for f in Release Release.gpg InRelease; do
  put_short "$root/deb/dists/stable/$f" "$dest/deb/dists/stable/$f"
done
put_short "$root/rpm/repodata/repomd.xml.asc" "$dest/rpm/repodata/repomd.xml.asc"
put_short "$root/rpm/repodata/repomd.xml" "$dest/rpm/repodata/repomd.xml"

# 5. client config
put_short "$root/lunge.sources" "$dest/lunge.sources"
put_short "$root/lunge.repo" "$dest/lunge.repo"

# 6. Explicit paths, not /lunge/*: the first 1,000 invalidation paths a
# month are free, and the immutable files never need it.
id=$(aws cloudfront create-invalidation --distribution-id "$distribution" \
  --query Invalidation.Id --output text --paths \
  "/lunge/deb/$bin/Packages" "/lunge/deb/$bin/Packages.gz" \
  /lunge/deb/dists/stable/Release /lunge/deb/dists/stable/Release.gpg /lunge/deb/dists/stable/InRelease \
  /lunge/rpm/repodata/repomd.xml /lunge/rpm/repodata/repomd.xml.asc \
  /lunge/lunge.sources /lunge/lunge.repo)
echo "invalidation $id"
aws cloudfront wait invalidation-completed --distribution-id "$distribution" --id "$id"
echo "published to $dest"
