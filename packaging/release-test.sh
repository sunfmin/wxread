#!/usr/bin/env bash
# Tests ./release.sh publish's end, after prepare: a cut that fails after pushing its tag deletes
# the tag's GitHub release, before the tag, so a retry starts from no release
# (one left on a deleted tag becomes a draft the tap's token cannot see, and
# the retry's mirror waits for it); one that pushed nothing deletes neither.
# And what it does with this repo's run: again when GitHub gave a job no
# runner, else no, and no tap run before it is green. And what a TERM leaves:
# the tag with the tap's run, or neither the tag nor this repo's run.
# git, gh and the build's tools are stubbed, on a copy of the script in a
# scratch repository.
set -euo pipefail
cd "$(dirname "$0")"
here=$PWD
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failures=0

# Every stub logs its call to $STUB_DIR/calls. gh keeps the release as the
# file $STUB_DIR/release, and gives wxread's release.yml run 8 once the tag is
# pushed, run 9 once dispatched, and the tap's run 7 once dispatched.
# STUB_OUTCOME: ok, run 8 is green and the tap's fails; timeout, run 8 stays
# queued; lost, run 8 failed with a job no runner took, all else is green;
# cancelled, someone cancelled run 8 with that job waiting; ran, run 8 failed
# on a runner; fail, cargo fails; stop, run 8 is queued and stop-tap, the tap's
# run is, as the script's first sleep brings it factorium's TERM.
mkdir "$work/bin"
stub() {
  # shellcheck disable=SC2016 # the stub expands it
  { echo '#!/usr/bin/env bash'; echo 'echo "$(basename "$0") $*" >>"$STUB_DIR/calls"'; cat; } >"$work/bin/$1"
  chmod +x "$work/bin/$1"
}
stub git <<'STUB'
[ "$1" != push ] || touch "$STUB_DIR/pushed"
STUB
stub sleep <<'STUB'
case $STUB_OUTCOME in stop*) kill -TERM "$PPID" ;; esac
STUB
stub gh <<'STUB'
case "$1 $2" in
  "workflow run") touch "$STUB_DIR/dispatched-${5#*/}" ;;
  "run list")
    case "$4 $STUB_OUTCOME" in
      sunfmin/homebrew-tap*)
        [ -f "$STUB_DIR/dispatched-homebrew-tap" ] || exit 0
        case "$STUB_OUTCOME" in
          lost) echo "7 completed success" ;;
          stop-tap) echo "7 queued " ;;
          *) echo "7 completed failure" ;;
        esac ;;
      *)
        [ -f "$STUB_DIR/pushed" ] || exit 0
        [ ! -f "$STUB_DIR/dispatched-wxread" ] || { echo "9 completed success"; exit 0; }
        case "$STUB_OUTCOME" in
          timeout | stop) echo "8 queued " ;;
          lost | ran) echo "8 completed failure" ;;
          cancelled) echo "8 completed cancelled" ;;
          *) echo "8 completed success" ;;
        esac ;;
    esac ;;
  "release view") [ -f "$STUB_DIR/release" ] ;;
  "release delete") [ -f "$STUB_DIR/release" ] && rm "$STUB_DIR/release" ;;
  api*)
    case "$2 $STUB_OUTCOME" in
      # As GitHub answered for a run whose macos-arm64 got no runner.
      */jobs\ lost | */jobs\ cancelled)
        echo "158758059322 cancelled 0 0"
        for job in 1 2 3 4 5; do echo "$job success $job 10"; done
        echo "158769171112 skipped null 0" ;;
      */jobs*) echo "1 failure 5 3" ;;
    esac ;;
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

# try_cut <name> <release before: none|yes> <STUB_OUTCOME> [limit]: release.sh
# prepare v1.2.3, then publish within limit seconds (0), their calls in $work/<name>/calls. It must
# fail, but for lost.
try_cut() {
  local dir=$work/$1 ended=succeeded must=failed mode
  [ "$3" != lost ] || must=succeeded
  mkdir -p "$dir/repo/packaging" "$dir/repo/crates/cli"
  cp "$here/release.sh" "$dir/repo/packaging/"
  printf '[workspace.package]\nversion = "1.2.3"\n' >"$dir/repo/Cargo.toml"
  printf '[package]\ndescription = "Does a thing"\n' >"$dir/repo/crates/cli/Cargo.toml"
  : >"$dir/calls"
  [ "$2" = none ] || touch "$dir/release"
  for mode in prepare publish; do
    PATH="$work/bin:$PATH" STUB_BIN=$work/bin STUB_DIR=$dir STUB_OUTCOME=$3 \
      RELEASE_WAIT_LIMIT=${4:-0} DIST=$dir/dist "$dir/repo/packaging/release.sh" "$mode" v1.2.3 \
      >>"$dir/out" 2>&1 || { ended=failed; break; }
  done
  [ "$ended" = "$must" ] || fail "$1" "the cut $ended: $(cat "$dir/out")"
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

name="a timeout cancels wxread's run before deleting the tag, the tap not begun"
try_cut "$name" none timeout
slug=$(line "$name" "gh run cancel 8 -R sunfmin/wxread")
t=$(line "$name" "$delete_tag")
if (( slug > 0 && slug < t )) && ! grep -q '^gh workflow run' "$work/$name/calls"; then
  echo "ok   $name"
else
  fail "$name" "calls: $(tr '\n' ';' <"$work/$name/calls")"
fi

name="a run with a job no runner took is run again on its tag, then the tap's"
try_cut "$name" none lost 60
dispatched=$(grep '^gh workflow run' "$work/$name/calls" || true)
if [ "$dispatched" = "gh workflow run release.yml -R sunfmin/wxread -f tag=v1.2.3
gh workflow run release.yml -R sunfmin/homebrew-tap -f repo=wxread -f tag=v1.2.3" ] &&
  [ -z "$(line "$name" "$delete_tag")" ]; then
  echo "ok   $name"
else
  fail "$name" "calls: $(tr '\n' ';' <"$work/$name/calls")"
fi

for outcome in cancelled ran; do
  name="a run that ended '$outcome' is not run again, and the tap has none"
  try_cut "$name" none "$outcome" 60
  if [ -z "$(line "$name" "$delete_tag")" ] || grep -q '^gh workflow run' "$work/$name/calls"; then
    fail "$name" "calls: $(tr '\n' ';' <"$work/$name/calls")"
  else
    echo "ok   $name"
  fi
done

name="a TERM before the tap's run cancels wxread's and deletes the tag"
try_cut "$name" none stop 60
if [ -n "$(line "$name" "gh run cancel 8 -R sunfmin/wxread")" ] && [ -n "$(line "$name" "$delete_tag")" ] &&
  [ -n "$(line "$name" "git tag -d v1.2.3")" ] && ! grep -q '^gh workflow run' "$work/$name/calls"; then
  echo "ok   $name"
else
  fail "$name" "calls: $(tr '\n' ';' <"$work/$name/calls")"
fi

name="a TERM while the tap's run goes on leaves the run and the tag"
try_cut "$name" none stop-tap 60
if grep -q '^gh workflow run release.yml -R sunfmin/homebrew-tap' "$work/$name/calls" &&
  ! grep -q -e '^gh run cancel' -e '^git tag -d' -e ' :refs/tags/' "$work/$name/calls"; then
  echo "ok   $name"
else
  fail "$name" "calls: $(tr '\n' ';' <"$work/$name/calls")"
fi

[ "$failures" -eq 0 ] || {
  echo "release-test: $failures failed" >&2
  exit 1
}
