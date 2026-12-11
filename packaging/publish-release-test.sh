#!/usr/bin/env bash
# Tests ./publish-release.sh with gh stubbed: whatever state the tag's release
# is in before, it ends published with the archives and SHA256SUMS. A draft
# left by a failed cut once stayed a draft, which another repository's token
# cannot see.
set -euo pipefail
cd "$(dirname "$0")"
here=$PWD
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failures=0

# The stub keeps the release in $work/release: absent, or a line "draft" or
# "published" followed by its files. It requires --verify-tag wherever gh
# could otherwise make the tag.
mkdir "$work/bin"
cat >"$work/bin/gh" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
state=$STUB_DIR/release
echo "gh $*" >>"$STUB_DIR/calls"
[ "$1" = release ] || exit 2
verb=$2
shift 3
verified() { case " $* " in *" --verify-tag "*) true ;; *) echo "stub: no --verify-tag" >&2; exit 3 ;; esac; }
files() { while [ "$#" -gt 0 ] && [ "$1" != -- ]; do shift; done; shift; printf '%s\n' "$@"; }
case $verb in
  view) [ -f "$state" ] ;;
  upload) [ -f "$state" ] || exit 1; files "$@" >>"$state" ;;
  edit)
    verified "$@"
    case " $* " in *" --draft=false "*) sed -i.bak '1s/.*/published/' "$state" ;; esac
    ;;
  create)
    verified "$@"
    [ ! -f "$state" ] || exit 1
    { echo published; files "$@"; } >"$state"
    ;;
  *) exit 2 ;;
esac
STUB
chmod +x "$work/bin/gh"

# run <name> <state before: none|draft|published>
run() {
  local name=$1 dir=$work/$1
  mkdir -p "$dir/dist"
  for a in macos-arm64.tar.gz macos-x86_64.tar.gz linux-arm64.tar.gz \
    linux-x86_64.tar.gz windows-arm64.zip windows-x86_64.zip; do
    echo "$a" >"$dir/dist/wxread-1.2.3-$a"
  done
  [ "$2" = none ] || echo "$2" >"$dir/release"
  if PATH="$work/bin:$PATH" STUB_DIR=$dir GH_REPO=o/wxread \
    "$here/publish-release.sh" v1.2.3 "$dir/dist" >"$dir/out" 2>&1; then
    check "$name" "$dir"
  else
    fail "$name" "exit $?: $(cat "$dir/out")"
  fi
}

check() {
  local first missing
  first=$(head -n1 "$2/release")
  missing=$(cd "$2/dist" && for f in *; do grep -qx -- "$f" "$2/release" || echo "$f"; done)
  if [ "$first" != published ]; then
    fail "$1" "the release is '$first', not published; gh calls: $(tr '\n' ';' <"$2/calls")"
  elif [ -n "$missing" ]; then
    fail "$1" "the release lacks: $missing"
  elif ! grep -qx SHA256SUMS "$2/release"; then
    fail "$1" "the release lacks SHA256SUMS"
  else
    echo "ok   $1"
  fi
}

fail() {
  echo "FAIL $1: $2" >&2
  failures=$((failures + 1))
}

run "a missing release is created" none
run "a draft a failed cut left is published" draft
run "a published release stays published" published

[ "$failures" -eq 0 ] || {
  echo "publish-release-test: $failures failed" >&2
  exit 1
}
