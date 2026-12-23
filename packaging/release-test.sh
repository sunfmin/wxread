#!/usr/bin/env bash
# Tests ./release.sh cut's end: a cut that fails after pushing its tag deletes
# the tag's GitHub release, before the tag, so a retry starts from no release
# (one left on a deleted tag becomes a draft the tap's token cannot see, and
# the retry's mirror waits for it); one that pushed nothing deletes neither.
# git, gh and the build's tools are stubbed, on a copy of the script in a
# scratch repository.
set -euo pipefail
cd "$(dirname "$0")"
here=$PWD
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failures=0

# Every stub logs its call to $STUB_DIR/calls. gh keeps the release as the
# file $STUB_DIR/release, and gives the tap's release.yml run 7 once it was
# dispatched. It fails after wxread's run 8 succeeds, or both are still
# outstanding at the timeout. STUB_OUTCOME=fail fails cargo.
mkdir "$work/bin"
stub() {
  # shellcheck disable=SC2016 # the stub expands it
  { echo '#!/usr/bin/env bash'; echo 'echo "$(basename "$0") $*" >>"$STUB_DIR/calls"'; cat; } >"$work/bin/$1"
  chmod +x "$work/bin/$1"
}
stub git <<'STUB'
exit 0
STUB
stub gh <<'STUB'
case "$1 $2" in
  "workflow run") touch "$STUB_DIR/dispatched" ;;
  "run list")
    [ -f "$STUB_DIR/dispatched" ] || exit 0
    case "$4 $STUB_OUTCOME" in
      "sunfmin/wxread timeout") echo "8 queued " ;;
      "sunfmin/homebrew-tap timeout") echo "7 in_progress " ;;
      sunfmin/wxread*) echo "8 completed success" ;;
      sunfmin/homebrew-tap*) echo "7 completed failure" ;;
    esac ;;
  "release view") [ -f "$STUB_DIR/release" ] ;;
  "release delete") [ -f "$STUB_DIR/release" ] && rm "$STUB_DIR/release" ;;
  api*) case $2 in */jobs) echo "1 failure 5 3" ;; esac ;;
esac
STUB
stub rustup <<'STUB'
case $1 in
  target) printf '%s\n' aarch64-apple-darwin x86_64-apple-darwin ;;
  which) echo "$STUB_BIN/cargo" ;;
esac
STUB
stub cargo <<'STUB'
[ "${STUB_OUTCOME:-}" != fail ] || exit 1
while [ "$1" != --target ]; do shift; done
mkdir -p "target/$2/release" && touch "target/$2/release/wxread"
STUB
stub arch <<'STUB'
exit 1
STUB
stub lipo <<'STUB'
case $1 in
  -create) printf '#!/bin/sh\necho "wxread 1.2.3"\n' >"$3" && chmod +x "$3" ;;
  -archs) echo "x86_64 arm64" ;;
esac
STUB
stub ruby <<'STUB'
exit 0
STUB

# try_cut <name> <release before: none|yes> <outcome: ok|fail|timeout>: release.sh cut
# v1.2.3, which must fail, its calls in $work/<name>/calls.
try_cut() {
  local dir=$work/$1
  mkdir -p "$dir/repo/packaging" "$dir/repo/crates/cli"
  cp "$here/release.sh" "$dir/repo/packaging/"
  printf '[workspace.package]\nversion = "1.2.3"\n' >"$dir/repo/Cargo.toml"
  printf '[package]\ndescription = "Does a thing"\n' >"$dir/repo/crates/cli/Cargo.toml"
  : >"$dir/calls"
  [ "$2" = none ] || touch "$dir/release"
  if PATH="$work/bin:$PATH" STUB_BIN=$work/bin STUB_DIR=$dir STUB_OUTCOME=$3 \
    RELEASE_WAIT_LIMIT=0 DIST=$dir/dist "$dir/repo/packaging/release.sh" cut v1.2.3 >"$dir/out" 2>&1; then
    fail "$1" "the cut succeeded: $(cat "$dir/out")"
  fi
}

# line <name> <call>: the number of the call's line in the log, or nothing.
line() { grep -nxF -- "$2" "$work/$1/calls" | cut -d: -f1 | head -n1; }

fail() {
  echo "FAIL $1: $2" >&2
  failures=$((failures + 1))
}

delete_release="gh release delete v1.2.3 -R sunfmin/wxread --yes"
delete_tag="git push --quiet origin :refs/tags/v1.2.3"

name="a failed cut that pushed its tag deletes its release, then the tag"
try_cut "$name" yes ok
r=$(line "$name" "$delete_release") t=$(line "$name" "$delete_tag")
if [ -z "$r" ] || [ -z "$t" ] || [ "$r" -gt "$t" ] || [ -f "$work/$name/release" ]; then
  fail "$name" "release delete at '${r}', tag delete at '${t}'; calls: $(tr '\n' ';' <"$work/$name/calls")"
else
  echo "ok   $name"
fi

name="a failed cut that pushed its tag, with no release, deletes the tag"
try_cut "$name" none ok
if [ -z "$(line "$name" "$delete_tag")" ] || [ -n "$(line "$name" "$delete_release")" ]; then
  fail "$name" "calls: $(tr '\n' ';' <"$work/$name/calls")"
else
  echo "ok   $name"
fi

name="a failed cut that pushed nothing deletes neither release nor tag"
try_cut "$name" yes fail
if grep -q -e '^gh release' -e ':refs/tags/' "$work/$name/calls" || [ ! -f "$work/$name/release" ]; then
  fail "$name" "calls: $(tr '\n' ';' <"$work/$name/calls")"
else
  echo "ok   $name"
fi

name="a timeout cancels both the tap and wxread before deleting the tag"
try_cut "$name" none timeout
tap=$(line "$name" "gh run cancel 7 -R sunfmin/homebrew-tap")
slug=$(line "$name" "gh run cancel 8 -R sunfmin/wxread")
t=$(line "$name" "$delete_tag")
if (( tap > 0 && slug > 0 && tap < t && slug < t )); then
  echo "ok   $name"
else
  fail "$name" "calls: $(tr '\n' ';' <"$work/$name/calls")"
fi

[ "$failures" -eq 0 ] || {
  echo "release-test: $failures failed" >&2
  exit 1
}
