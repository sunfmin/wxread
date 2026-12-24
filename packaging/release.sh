#!/bin/sh
# One version of wxread (sunfmin/homebrew-tap's README is the contract): this
# repo builds it; sunfmin/homebrew-tap's release workflow signs, notarizes and
# publishes it. factorium.toml's [cut] runs `packaging/release.sh prepare
# $FACTORIUM_VERSION` as its step and `publish` as its wait, off the host's
# heavy queue, in one worktree at the base's tip, then factorium tags what
# they left at HEAD and `brew upgrade`s sunfmin/tap/wxread.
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
#   release.sh prepare <vX.Y.Z>
#                             the cut's part that uses the host: writes X.Y.Z
#                             to Cargo.toml (and Cargo.lock), commits it and
#                             builds it into $DIST. Tags nothing and asks
#                             GitHub for no run.
#   release.sh publish <vX.Y.Z>
#                             the cut's part that waits, after prepare in the
#                             same tree at the same commit: tags it v<X.Y.Z>,
#                             pushes the tag and waits for the release.yml it
#                             starts here; once that is green, runs the tap's
#                             and waits for it (RELEASE_WAIT_LIMIT seconds for
#                             all, from publish's start, default 3300). A run
#                             that failed as GitHub gave it no runner is run
#                             again on the same tag within that limit. On
#                             failure cancels the outstanding run and deletes
#                             the tag here and on origin, with its GitHub
#                             release if one was made, and exits 75
#                             (EX_TEMPFAIL: factorium tries the cut again by
#                             itself) when GitHub's want of a runner alone
#                             ended it, else 1. The tap then holds
#                             nothing of this version, unless it was the tap's
#                             own run that failed or was late after publishing
#                             (its mirror comes last): that stays, and the
#                             next cut publishes over it. On TERM it leaves
#                             the tag and the tap's run both while that run
#                             goes on or is green, else takes back both the
#                             tag and this repo's run. Publishes nothing from
#                             this host.
#   release.sh cut <vX.Y.Z>   prepare, then publish: a release by hand.
#
# DIST names the directory `prepare` builds into, dist/ by default.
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
# EX_TEMPFAIL: the exit factorium's [cut] reads as the release host having had
# no room, not as a failure.
NO_RUNNER=75

usage() {
    echo "usage: release.sh build <vX.Y.Z> <outdir> | desc [<text>] | prepare|publish|cut <vX.Y.Z>" >&2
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
        echo "release: v$1 is not v$(version), the version in Cargo.toml: prepare it (release.sh prepare v$1), or build v$(version)" >&2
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

# never_ran <jobs>: the run has jobs, and none has had a runner. Jobs that
# could not be read say neither.
never_ran() {
    [ -n "$1" ] && ! echo "$1" | grep -Eqv ' (0|null) 0$'
}

# missing_runner <repo> <jobs>: a run that failed did so only as GitHub gave it
# no runner. The tap's: nothing ran. This repo's: one job of the matrix can
# lack a runner when the others built, and GitHub calls that job cancelled or
# failure; a job that failed on a runner would fail again.
missing_runner() {
    if [ "$1" = "$TAP" ]; then
        never_ran "$2"
    else
        echo "$2" | awk '$2 == "success" || $2 == "skipped" { next }
            ($2 == "cancelled" || $2 == "failure") && $3 == "0" && $4 == "0" { lost = 1; next }
            { failed = 1 }
            END { exit !(lost && !failed) }'
    fi
}

# in_time: publish's limit is not up.
in_time() {
    [ $(($(date +%s) - started)) -lt "$limit" ]
}

# dispatch: runs $repo's release.yml for the tag. The last run's id is kept
# first, even if gh fails: until a newer run appears, that one's failure is
# not acted on again.
dispatch() {
    before=${current%% *} current=''
    if [ "$repo" = "$TAP" ]; then
        gh workflow run release.yml -R "$TAP" -f "repo=$NAME" -f "tag=$tag"
        publishing=yes
    else
        gh workflow run release.yml -R "$SLUG" -f "tag=$tag"
    fi
}

# poll: the run now, or $current when it cannot be read.
poll() {
    found=$(latest_run "$repo" "$before") || {
        echo "release: gh run list -R $repo failed; trying again" >&2
        found=
    }
    if [ -n "$found" ] && [ "${found%% *}" != "${current%% *}" ]; then
        echo "release: waiting for https://github.com/$repo/actions/runs/${found%% *}" >&2
    fi
    echo "${found:-$current}"
}

# check_run: $current is not green: runs it again when it had no runner, and
# fails the cut when it failed otherwise or the limit is up: with NO_RUNNER
# when that is all that is wrong, as that hides the failure for a day.
check_run() {
    run=${current%% *} state=${current#* } code=1
    case "$state" in
    completed*)
        publishing=''
        ran=$(run_jobs "$repo" "$run")
        annotations "$repo" "$ran" >&2
        if [ "$state" = "completed failure" ] && missing_runner "$repo" "$ran"; then
            lost="${lost:-; GitHub gave no runner to run} $run"
            if in_time; then
                echo "release: a job in $repo run $run had no runner: running it again" >&2
                dispatch
                return
            fi
            code=$NO_RUNNER
        fi
        echo "release: run $run of $repo $tag ended '$state'$lost" >&2
        gh run view "$run" -R "$repo" --log-failed >&2 || true
        exit "$code"
        ;;
    esac
    in_time || {
        if [ -n "$run" ]; then
            echo "release: run $run of $repo $tag still '$state' after ${limit}s: gh run view $run -R $repo$lost" >&2
            # Not one that waits for something else (another run, an approval).
            case "$state" in
            queued* | in_progress*) never_ran "$(run_jobs "$repo" "$run")" && code=$NO_RUNNER ;;
            esac
        else
            echo "release: no release.yml run of $NAME $tag in $repo after ${limit}s$lost" >&2
            # $before, the last run there was, is one that had no runner.
            case "$lost" in *" $before") code=$NO_RUNNER ;; esac
        fi
        exit "$code"
    }
}

# wait_green: until $repo's run newer than $before is green.
wait_green() {
    while :; do
        # Not into $current: a TERM ends the poll with nothing read, and
        # stopped cancels the run $current names.
        now=$(poll)
        current=$now
        [ "${current#* }" != "completed success" ] || return 0
        check_run
        sleep 15
    done
}

# cancel_run: the push or dispatch can have taken effect even if the cut
# failed before we saw the run.
cancel_run() {
    for attempt in 1 2 3; do
        [ -z "$current" ] || break
        [ "$attempt" = 1 ] || sleep 5
        current=$(latest_run "$repo" "$before") || current=
    done
    case "$current" in
    *" completed "*) return ;;
    '') echo "release: no release.yml run of $NAME $tag in $repo found to cancel" >&2; return ;;
    esac
    run=${current%% *}
    gh run cancel "$run" -R "$repo" >/dev/null ||
        echo "release: could not cancel run $run: gh run cancel $run -R $repo" >&2
}

# end_cut, on the cut's exit: on success the tag stays, for factorium's tag
# step to find on HEAD. Otherwise cancel the outstanding run before deleting
# the tag here and on origin. A tag we pushed takes its GitHub release
# with it, deleted first: one left on a deleted tag becomes a draft,
# which the tap's token cannot see, and the next cut's mirror waits for it.
end_cut() {
    status=$?
    [ "$status" -ne 0 ] || return 0
    publishing=''
    if [ "$pushed" = yes ]; then
        cancel_run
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

# stopped, on TERM, which factorium sends as the wait's limit is up or its
# daemon stops, KILL 2s later: too short for end_cut. A tap's run that goes on
# or is green is left with its tag: factorium waits for the version the tag
# names. With none, nothing would publish the tag, so it is taken back, and
# this repo's run cancelled beside it, not before. A run not seen yet, or whose
# cancel did not get through, fails on the missing tag and publishes nothing; a
# release already made stays, as a draft the next cut's run publishes.
stopped() {
    trap '' TERM
    trap - EXIT
    # What is not there to take back is no failure.
    set +e
    if [ "$publishing" = yes ]; then
        echo "release: stopped: $NAME $tag is left to the tap's run, with its tag: https://github.com/$TAP/actions" >&2
        exit 143
    fi
    [ "$tagged" != yes ] || git tag -d "$tag" >/dev/null
    if [ "$pushed" = yes ]; then
        case "$current" in
        '' | *" completed "*) ;;
        *) gh run cancel "${current%% *}" -R "$repo" >/dev/null & ;;
        esac
        git push --quiet origin ":refs/tags/$tag" &
        wait
    fi
    exit 143
}

# untaken: a tag already on origin is another cut's: no version is taken twice.
untaken() {
    there=$(git ls-remote origin "refs/tags/$tag")
    [ -z "$there" ] || {
        echo "release: origin has $tag already: cut the next version" >&2
        exit 1
    }
}

# prepare: $tag's version committed and built here, as the tap's runner will: a
# tag goes out only on a commit that builds at its version. $DIST/prepared says
# which tag and commit.
prepare() {
    untaken
    set_version "${tag#v}"
    build "${tag#v}" "$DIST"
    echo "$tag $(git rev-parse HEAD)" >"$DIST/prepared"
    echo "release: $NAME $tag is prepared: packaging/release.sh publish $tag tags and publishes it"
}

# publish: the tag, this repo's run on it, then the tap's.
publish() {
    [ "$(cat "$DIST/prepared" 2>/dev/null)" = "$tag $(git rev-parse HEAD)" ] || {
        echo "release: $NAME $tag is not prepared at this commit: packaging/release.sh prepare $tag" >&2
        exit 1
    }
    untaken
    started=$(date +%s)
    # Room for two runs GitHub gives no runner (it gives up after 900 to 1010s)
    # and then a slow green run here (40 of the last 45 took at most 610s, half
    # at most 298s) and at the tap (281 and 572s, its mirror included).
    # factorium.toml's [cut] limit is over it.
    limit=${RELEASE_WAIT_LIMIT:-3300}
    # $repo is the one whose run is waited for, $current that run as latest_run
    # says it, $before the last one of an earlier cut of this same tag.
    tap_before=$(latest_run "$TAP")
    before=$(latest_run "$SLUG")
    before=${before%% *} repo=$SLUG current=''
    # What end_cut and stopped undo or leave. publishing: the tap's run goes on
    # or is green. lost: what a cut that fails adds to its reason once a run
    # got no runner.
    tagged='' pushed='' publishing='' lost=''
    trap end_cut EXIT
    trap stopped TERM
    # Each is set before its command: a TERM can come as that ends.
    tagged=yes
    git tag -a "$tag" -m "$tag" || {
        tagged=''
        exit 1
    }
    pushed=yes
    git push --quiet origin "refs/tags/$tag" || {
        pushed=''
        exit 1
    }
    wait_green
    # Only now: what the tap publishes, Homebrew offers, and a run here that
    # fails takes the tag back.
    repo=$TAP current=$tap_before
    dispatch
    wait_green
    echo "release: $NAME $tag is published ($(($(date +%s) - started))s)"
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
prepare | publish | cut) [ $# -eq 2 ] || usage ;;
*) usage ;;
esac
check_tag "$2"
tag=$2
case "$1" in
prepare) prepare ;;
publish) publish ;;
cut)
    prepare
    publish
    ;;
esac
