#!/usr/bin/env bash
# publish-release.sh <vX.Y.Z> <dir>: what release.yml's publish job runs. It
# writes <dir>/SHA256SUMS over the six archives in <dir> and puts them all on
# this repository's release <vX.Y.Z> (gh, GH_REPO and GH_TOKEN from the
# environment), made if missing, the tag on origin required.
#
# When it succeeds the release is published, never a draft: a cut that fails
# withdraws its tag, and GitHub turns a release already published on it into
# a draft, which the tag's next run finds and must publish again. Another
# repository's token (sunfmin/homebrew-tap's) cannot see a draft, and waits
# for it until its cut fails too.
set -euo pipefail
tag=$1
cd "$2"
[ "$(ls | wc -l)" -eq 6 ] || {
  ls
  echo "::error::not six archives"
  exit 1
}
sha256sum -- * >SHA256SUMS
cat SHA256SUMS
if gh release view "$tag" >/dev/null 2>&1; then
  gh release upload "$tag" --clobber -- *
  gh release edit "$tag" --verify-tag --draft=false >/dev/null
else
  gh release create "$tag" --verify-tag --title "wxread ${tag#v}" \
    --notes "wxread ${tag#v} for macOS, Linux and Windows, arm64 and x86_64. The macOS archives are unsigned: the signed, notarized build is \`brew install sunfmin/tap/wxread\`." \
    -- *
fi
echo "published https://github.com/$GH_REPO/releases/tag/$tag"
