#!/usr/bin/env bash
# Tests ./release.sh cut's end: a cut that fails after pushing its tag deletes
# the tag's GitHub release, before the tag, so a retry starts from no release
# (one left on a deleted tag becomes a draft the tap's token cannot see, and
# the retry's mirror waits for it); one that pushed nothing deletes neither.
# And the formula's desc: crates/cli/Cargo.toml's description, refused by the
# dry run (release.sh desc) when it breaks the tap's standard, and written
# with `# audience: agent` when the repo holds its agent skill.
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
# dispatched; the run fails, having run its job. STUB_BUILD=fail fails cargo.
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
  "run list") [ ! -f "$STUB_DIR/dispatched" ] || echo 7 ;;
  "run view") case " $* " in *" --json "*) echo "completed failure" ;; esac ;;
  "release view") [ -f "$STUB_DIR/release" ] ;;
  "release delete") [ -f "$STUB_DIR/release" ] && rm "$STUB_DIR/release" ;;
  api*) case $2 in */jobs) echo "1 5 3" ;; esac ;;
esac
STUB
stub rustup <<'STUB'
case $1 in
  target) printf '%s\n' aarch64-apple-darwin x86_64-apple-darwin ;;
  which) echo "$STUB_BIN/cargo" ;;
esac
STUB
stub cargo <<'STUB'
[ "${STUB_BUILD:-}" != fail ] || exit 1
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

# repo <dir> <desc>: a scratch repository in <dir>/repo, at 1.2.3, its cli's
# description <desc>, with the agent skill.
repo() {
  mkdir -p "$1/repo/packaging" "$1/repo/crates/cli" "$1/repo/skills/wxread"
  cp "$here/release.sh" "$1/repo/packaging/"
  printf '[workspace.package]\nversion = "1.2.3"\n' >"$1/repo/Cargo.toml"
  printf '[package]\nname = "wxread"\ndescription = "%s"\n' "$2" >"$1/repo/crates/cli/Cargo.toml"
  touch "$1/repo/skills/wxread/SKILL.md"
}

# try_cut <name> <release before: none|yes> <build: ok|fail>: release.sh cut
# v1.2.3, which must fail, its calls in $work/<name>/calls.
try_cut() {
  local dir=$work/$1
  repo "$dir" "Does a thing"
  : >"$dir/calls"
  [ "$2" = none ] || touch "$dir/release"
  if PATH="$work/bin:$PATH" STUB_BIN=$work/bin STUB_DIR=$dir STUB_BUILD=$3 \
    DIST=$dir/dist "$dir/repo/packaging/release.sh" cut v1.2.3 >"$dir/out" 2>&1; then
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

# desc_refused <text>: the dry run refuses <text>.
desc_refused() {
  local name="the dry run refuses the desc '$1'"
  if "$work/descs/repo/packaging/release.sh" desc "$1" >/dev/null 2>&1; then
    fail "$name" "it was taken"
  else
    echo "ok   $name"
  fi
}
repo "$work/descs" "Does a thing"
desc_refused "The x binary: parses a command"
desc_refused ""
desc_refused "wxread reads WeChat"
desc_refused "Reads WeChat."
desc_refused "Parses a command line"
desc_refused "$(printf 'a%.0s' $(seq 81))"

name="the dry run prints Cargo.toml's description when the tap takes it"
said=$("$work/descs/repo/packaging/release.sh" desc 2>&1) || true
[ "$said" = "Does a thing" ] && echo "ok   $name" || fail "$name" "it said '$said'"

name="a build refuses a desc the tap does not take, before it builds"
dir=$work/bad-desc
repo "$dir" "The x binary: parses a command"
: >"$dir/calls"
if PATH="$work/bin:$PATH" STUB_BIN=$work/bin STUB_DIR=$dir \
  "$dir/repo/packaging/release.sh" build v1.2.3 "$dir/dist" >"$dir/out" 2>&1 ||
  grep -q '^cargo' "$dir/calls"; then
  fail "$name" "calls: $(tr '\n' ';' <"$dir/calls"); out: $(cat "$dir/out")"
else
  echo "ok   $name"
fi

name="a build writes the desc and the audience marker into the formula"
dir=$work/formula
repo "$dir" "Does a thing, for an agent"
: >"$dir/calls"
(cd "$dir/repo" && PATH="$work/bin:$PATH" STUB_BIN=$work/bin STUB_DIR=$dir \
  ./packaging/release.sh build v1.2.3 "$dir/dist" >"$dir/out" 2>&1) || true
rb=$dir/dist/wxread.rb
if [ -f "$rb" ] && grep -qxF '  desc "Does a thing, for an agent"' "$rb" &&
  [ "$(grep -cxF '# audience: agent' "$rb")" = 1 ]; then
  echo "ok   $name"
else
  fail "$name" "out: $(cat "$dir/out"); formula: $(cat "$rb" 2>/dev/null)"
fi

name="a repo without its agent skill writes no audience marker"
rm "$dir/repo/skills/wxread/SKILL.md"
(cd "$dir/repo" && PATH="$work/bin:$PATH" STUB_BIN=$work/bin STUB_DIR=$dir \
  ./packaging/release.sh build v1.2.3 "$dir/dist" >"$dir/out" 2>&1) || true
if [ -f "$rb" ] && ! grep -q '^# audience' "$rb"; then
  echo "ok   $name"
else
  fail "$name" "out: $(cat "$dir/out"); formula: $(cat "$rb" 2>/dev/null)"
fi

[ "$failures" -eq 0 ] || {
  echo "release-test: $failures failed" >&2
  exit 1
}
