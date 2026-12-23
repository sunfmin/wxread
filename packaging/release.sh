#!/bin/sh
# One version of wxread (sunfmin/homebrew-tap's README is the contract): this
# repo builds it; sunfmin/homebrew-tap's release workflow signs, notarizes and
# publishes it. factorium.toml's cut step runs `packaging/release.sh cut
# $FACTORIUM_VERSION` in a worktree at the base's tip, then factorium tags
# what it left at HEAD and `brew upgrade`s sunfmin/tap/wxread.
#
#   release.sh build <vX.Y.Z> <outdir>
#                             what the tap's workflow runs at the tag: release
#                             builds of aarch64 and x86_64 on rustup's stable
#                             toolchain, each checked to say `wxread X.Y.Z`,
#                             `lipo -create`d into <outdir>/wxread, and the
#                             formula <outdir>/wxread.rb, its url and sha256
#                             left as @URL@ and @SHA256@ for the tap to fill
#                             in. X.Y.Z must be Cargo.toml's version. Signs
#                             nothing, needs no secret.
#   release.sh desc [<text>]  the dry run of the formula's desc: prints it, or
#                             refuses it as build does, with why. The desc is
#                             crates/cli/Cargo.toml's description, its one
#                             home; <text> checks that text instead.
#   release.sh cut <vX.Y.Z>   writes X.Y.Z to Cargo.toml (and Cargo.lock) and
#                             commits it, tags it v<X.Y.Z>, builds it, pushes
#                             the tag and runs the tap's release.yml. Waits
#                             for both that run and the tag's release.yml here
#                             (RELEASE_WAIT_LIMIT seconds from the cut's start,
#                             default 2400). Retries a missing runner on the
#                             same tag within that limit. On failure cancels
#                             outstanding runs and deletes the tag here and on
#                             origin, with its GitHub release if one was made.
#                             Publishes nothing from this host.
#
# DIST names the directory `cut` builds into, dist/ by default.
set -eu
cd "$(dirname "$0")/.."

# A cut runs under factorium's daemon, whose PATH may lack rustup's
# ~/.cargo/bin. It goes last, so a cargo already on PATH still comes first;
# `toolchain` puts stable's own bin first below.
PATH="$PATH:$HOME/.cargo/bin"
export PATH

NAME=wxread
SLUG=sunfmin/wxread
REPO=https://github.com/$SLUG
TAP=sunfmin/homebrew-tap
TARGETS="aarch64-apple-darwin x86_64-apple-darwin"
DIST=${DIST:-dist}

usage() {
    echo "usage: release.sh build <vX.Y.Z> <outdir> | desc [<text>] | cut <vX.Y.Z>" >&2
    exit 2
}

# check_tag <tag>: a version tag vX.Y.Z, or usage.
check_tag() {
    printf '%s\n' "$1" | grep -Eqx 'v[0-9]+\.[0-9]+\.[0-9]+' || {
        echo "release: '$1' is not a version tag vX.Y.Z" >&2
        usage
    }
}

# The version Cargo builds: [workspace.package]'s.
version() {
    awk '/^\[/ { in_package = ($0 == "[workspace.package]") }
        in_package && /^version = / { gsub(/"/, "", $3); print $3; exit }' Cargo.toml
}

# desc: the formula's desc, crates/cli/Cargo.toml's description.
desc() {
    awk '/^\[/ { in_package = ($0 == "[package]") }
        in_package && /^description = "/ { sub(/^description = "/, ""); sub(/"$/, ""); print; exit }' crates/cli/Cargo.toml
}

# check_desc <text>: <text> is a desc the tap takes, one standard for every
# formula, or the release is refused with why: one line, at most 80
# characters, that says what the tool does, not its name, not a binary or
# a command parser, and no closing period.
check_desc() {
    why=
    lower=$(printf '%s' "$1" | tr '[:upper:]' '[:lower:]')
    case "$lower" in
    '') why="is empty" ;;
    *.) why="ends with a period" ;;
    "$NAME"*) why="starts with the tool's name, $NAME" ;;
    *binary*) why="says 'binary'" ;;
    *"parses a command"*) why="says 'parses a command'" ;;
    esac
    [ -n "$why" ] || [ "$(printf '%s' "$1" | LC_ALL=en_US.UTF-8 wc -m | tr -d ' ')" -le 80 ] || why="is over 80 characters"
    [ -z "$why" ] || {
        echo "release: the desc '$1' $why: change crates/cli/Cargo.toml's description" >&2
        exit 1
    }
}

# audience: the formula's audience marker, `# audience: agent`, when this repo
# holds the agent skill skills/<name>/SKILL.md; nothing otherwise.
audience() {
    [ ! -f "skills/$NAME/SKILL.md" ] || echo "# audience: agent"
}

# toolchain: rustup's stable toolchain with both targets, its own bin first on
# PATH. A `cargo` ahead of rustup's there (Homebrew's) has no Intel target, and
# rustup's proxy is not enough, as the cargo it starts still finds the `rustc`
# first on PATH. RUSTUP_TOOLCHAIN would override stable: the gate's nightly is
# not what a release is built with. A missing toolchain or target is installed
# (into ~/.rustup): the tap's runner has neither.
toolchain() {
    unset RUSTUP_TOOLCHAIN
    command -v rustup >/dev/null || {
        echo "release: building both arches needs rustup (https://rustup.rs)" >&2
        exit 1
    }
    installed=$(rustup target list --installed --toolchain stable 2>/dev/null) || installed=
    for target in $TARGETS; do
        printf '%s\n' "$installed" | grep -qx "$target" && continue
        # shellcheck disable=SC2086 # the targets are words
        rustup toolchain install stable --no-self-update --profile minimal \
            --target "$(echo $TARGETS | tr ' ' ,)" >&2
        break
    done
    PATH="$(dirname "$(rustup which --toolchain stable cargo)"):$PATH"
    export PATH
}

# build <X.Y.Z> <outdir>: the universal binary and the formula in <outdir>.
build() {
    [ "$1" = "$(version)" ] || {
        echo "release: v$1 is not v$(version), the version in Cargo.toml: cut it (release.sh cut v$1), or build v$(version)" >&2
        exit 1
    }
    description=$(desc)
    check_desc "$description"
    toolchain
    # build.rs stamps WXREAD_RELEASE as the version, whatever the checkout.
    WXREAD_RELEASE=$1
    export WXREAD_RELEASE
    slices=
    for target in $TARGETS; do
        cargo build --release --locked --quiet -p "$NAME" --target "$target"
        slice=target/$target/release/$NAME
        # A slice this machine cannot run (Intel, with no Rosetta) is
        # checked once it is in the universal binary, as the arch it runs.
        arch=${target%%-*}
        [ "$arch" = aarch64 ] && arch=arm64
        if arch "-$arch" /usr/bin/true 2>/dev/null; then
            said=$(arch "-$arch" "$slice" --version)
            [ "$said" = "$NAME $1" ] || {
                echo "release: $slice --version says '$said', not '$NAME $1'" >&2
                exit 1
            }
        else
            echo "release: this machine cannot run $arch: $slice --version was not checked" >&2
        fi
        slices="$slices $slice"
    done
    rm -rf "$2"
    mkdir -p "$2"
    # shellcheck disable=SC2086 # the slices are paths without spaces
    lipo -create -output "$2/$NAME" $slices
    archs=$(lipo -archs "$2/$NAME")
    [ "$archs" = "x86_64 arm64" ] || {
        echo "release: $2/$NAME holds '$archs', not 'x86_64 arm64'" >&2
        exit 1
    }
    said=$("$2/$NAME" --version)
    [ "$said" = "$NAME $1" ] || {
        echo "release: $2/$NAME --version says '$said', not '$NAME $1'" >&2
        exit 1
    }
    cat >"$2/$NAME.rb" <<FORMULA
$(audience)
class Wxread < Formula
  desc "$description"
  homepage "$REPO"
  url "@URL@"
  sha256 "@SHA256@"
  version "$1"
  license "Apache-2.0"

  depends_on :macos

  def install
    bin.install "wxread"
  end

  def caveats
    <<~EOS
      wxread reads WeChat's databases with their keys, which only the running
      WeChat holds and only root can read. Homebrew cannot get them: once,
      with WeChat logged in, run
        sudo wxread keys
      and store what it prints (\`wxread keys --help\` says how, and what to
      do in this release). Then \`wxread doctor\` names whatever else is
      missing, with its fix.
    EOS
  end

  test do
    assert_equal "wxread #{version}", shell_output("#{bin}/wxread --version").strip
  end
end
FORMULA
    ruby -c "$2/$NAME.rb" >/dev/null
}

# set_version <X.Y.Z>: Cargo.toml's [workspace.package] version and the
# workspace's entries in Cargo.lock, committed; nothing when they say it.
set_version() {
    [ "$1" = "$(version)" ] && return
    awk -v v="$1" '/^\[/ { in_package = ($0 == "[workspace.package]") }
        in_package && /^version = / { $0 = "version = \"" v "\"" } { print }' Cargo.toml >Cargo.toml.new
    mv Cargo.toml.new Cargo.toml
    (toolchain && cargo update --workspace --offline --quiet)
    git add Cargo.toml Cargo.lock
    git commit --quiet -m "$NAME $1"
}

# latest_run <repo> [after]: id, status and conclusion of the newest run for
# this tag after the given id. A push builds the tag. A dispatch names it in
# the title but runs on the default branch.
latest_run() {
    if [ "$1" = "$TAP" ]; then
        match=".event == \"workflow_dispatch\" and .displayTitle == \"$NAME $tag\""
    else
        match=".displayTitle == \"release $tag\" or (.event == \"push\" and .headBranch == \"$tag\")"
    fi
    gh run list -R "$1" --workflow release.yml --limit 50 \
        --json databaseId,displayTitle,headBranch,event,status,conclusion \
        --jq "[.[] | select(.databaseId > ${2:-0} and ($match))] | max_by(.databaseId) |
              select(.) | [.databaseId, .status, .conclusion] | join(\" \")"
}

# run_jobs <repo> <run>: each job's id, conclusion, runner id and step count.
# Only print a successful read: a failing gh api puts the error on stdout.
run_jobs() {
    for _ in 1 2 3 4 5; do
        jobs=$(gh api "repos/$1/actions/runs/$2/jobs" \
            --jq '.jobs[] | "\(.id) \(.conclusion) \(.runner_id) \(.steps | length)"') && echo "$jobs" && return
        echo "release: the jobs of run $2 could not be read; trying again" >&2
        sleep 5
    done
}

# annotations <repo> <jobs>: the only reason for a job that never ran.
annotations() {
    echo "$2" | while read -r job _; do
        [ -z "$job" ] || gh api "repos/$1/check-runs/$job/annotations" \
            --jq '.[] | "release: " + .annotation_level + ": " + .message' </dev/null || true
    done
}

# The tap retries only if nothing ran. Here a single matrix job can lack
# a runner even when the others built. A skipped publish doesn't count.
missing_runner() {
    if [ "$1" = "$TAP" ]; then
        [ -n "$2" ] && ! echo "$2" | grep -Eqv ' (0|null) 0$'
    else
        echo "$2" | grep -q ' failure 0 0$'
    fi
}

# in_time: the cut's limit is not up.
in_time() {
    [ $(($(date +%s) - started)) -lt "$limit" ]
}

# Save the last id before dispatch, even if gh fails. Until a newer run
# appears, keep polling both repos without acting on that failure again.
dispatch() {
    if [ "$1" = "$TAP" ]; then
        tap_before=${tap_run%% *} tap_run=''
        gh workflow run release.yml -R "$TAP" -f "repo=$NAME" -f "tag=$tag"
    else
        slug_before=${slug_run%% *} slug_run=''
        gh workflow run release.yml -R "$SLUG" -f "tag=$tag"
    fi
}

# poll <repo> <before> <last>: keep a known run through a failed read.
poll() {
    case "$3" in *" completed success") echo "$3"; return ;; esac
    found=$(latest_run "$1" "$2") || {
        echo "release: gh run list -R $1 failed; trying again" >&2
        found=
    }
    if [ -n "$found" ] && [ "${found%% *}" != "${3%% *}" ]; then
        echo "release: waiting for https://github.com/$1/actions/runs/${found%% *}" >&2
    fi
    echo "${found:-$3}"
}

# check_run <repo> <run>: leave waiting set until both runs succeed.
check_run() {
    run=${2%% *} state=${2#* }
    [ "$state" != "completed success" ] || return 0
    waiting=yes
    case "$state" in
    completed*)
        ran=$(run_jobs "$1" "$run")
        annotations "$1" "$ran" >&2
        if [ "$state" = "completed failure" ] && missing_runner "$1" "$ran"; then
            lost="${lost:-; GitHub gave no runner to run} $run"
            if in_time; then
                echo "release: a job in $1 run $run had no runner: running it again" >&2
                dispatch "$1"
                return
            fi
        fi
        echo "release: run $run of $1 $tag ended '$state'$lost" >&2
        gh run view "$run" -R "$1" --log-failed >&2 || true
        exit 1
        ;;
    esac
    in_time || {
        if [ -n "$run" ]; then
            echo "release: run $run of $1 $tag still '$state' after ${limit}s: gh run view $run -R $1$lost" >&2
        else
            echo "release: no release.yml run of $NAME $tag in $1 after ${limit}s$lost" >&2
        fi
        exit 1
    }
}

# cancel_run <repo> <before> <run>: the push or dispatch can have taken
# effect even if the cut failed before we saw the run.
cancel_run() {
    current=$3
    for attempt in 1 2 3; do
        [ -z "$current" ] || break
        [ "$attempt" = 1 ] || sleep 5
        current=$(latest_run "$1" "$2") || current=
    done
    case "$current" in
    *" completed "*) return ;;
    '') echo "release: no release.yml run of $NAME $tag in $1 found to cancel" >&2; return ;;
    esac
    run=${current%% *}
    gh run cancel "$run" -R "$1" >/dev/null ||
        echo "release: could not cancel run $run: gh run cancel $run -R $1" >&2
}

# end_cut, on the cut's exit: on success the tag stays, for factorium's tag
# step to find on HEAD. Otherwise cancel outstanding runs before deleting
# the tag here and on origin. A tag we pushed takes its GitHub release
# with it, deleted first: one left on a deleted tag becomes a draft,
# which the tap's token cannot see, and the next cut's mirror waits for it.
end_cut() {
    status=$?
    [ "$status" -ne 0 ] || return 0
    if [ "$pushed" = yes ]; then
        cancel_run "$TAP" "$tap_before" "$tap_run"
        cancel_run "$SLUG" "$slug_before" "$slug_run"
        if gh release view "$tag" -R "$SLUG" >/dev/null 2>&1; then
            gh release delete "$tag" -R "$SLUG" --yes ||
                echo "release: could not delete $SLUG's release $tag: gh release delete $tag -R $SLUG --yes" >&2
        fi
        git push --quiet origin ":refs/tags/$tag" ||
            echo "release: could not delete origin's $tag: git push origin :refs/tags/$tag" >&2
    fi
    [ "$tagged" != yes ] || git tag -d "$tag" >/dev/null
    exit "$status"
}

case "${1:-}" in
build)
    [ $# -eq 3 ] || usage
    check_tag "$2"
    build "${2#v}" "$3"
    echo "release: built $NAME ${2#v}, universal, in $3"
    exit 0
    ;;
desc)
    [ $# -le 2 ] || usage
    text=$(desc)
    [ $# -eq 1 ] || text=$2
    check_desc "$text"
    printf '%s\n' "$text"
    exit 0
    ;;
cut) [ $# -eq 2 ] || usage ;;
*) usage ;;
esac
check_tag "$2"
tag=$2
started=$(date +%s)
# Room for the build, two runs GitHub gives no runner (it gives up after about
# 900s) and a green one (about 200s).
limit=${RELEASE_WAIT_LIMIT:-2400}
# lost: what a cut that fails adds to its reason once a run got no runner.
tagged='' pushed='' lost=''
trap end_cut EXIT

# A tag already on origin is another cut's: this one takes no version twice.
[ -z "$(git ls-remote origin "refs/tags/$tag")" ] || {
    echo "release: origin has $tag already: cut the next version" >&2
    exit 1
}
set_version "${tag#v}"
git tag -a "$tag" -m "$tag"
tagged=yes
# Built here first: a tag goes out only on a commit that builds at its version.
build "${tag#v}" "$DIST"
# Ignore runs from earlier cuts of this same tag.
tap_run=$(latest_run "$TAP")
slug_run=$(latest_run "$SLUG")
slug_before=${slug_run%% *} slug_run=''
git push --quiet origin "refs/tags/$tag"
pushed=yes
dispatch "$TAP"
while :; do
    slug_run=$(poll "$SLUG" "$slug_before" "$slug_run")
    tap_run=$(poll "$TAP" "$tap_before" "$tap_run")
    waiting=''
    check_run "$SLUG" "$slug_run"
    check_run "$TAP" "$tap_run"
    [ "$waiting" = yes ] || break
    sleep 15
done
echo "release: $NAME $tag is published ($(($(date +%s) - started))s)"
