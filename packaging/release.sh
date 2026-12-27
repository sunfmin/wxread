#!/bin/sh
# sendoff and the tap call build with a version tag and an output directory.
# The tap fills the formula and signs and notarizes the universal binary.
# desc checks the formula description without building.
set -eu
cd "$(dirname "$0")/.."

# Keep any cargo already on PATH ahead of rustup's fallback.
# `toolchain` puts stable's own bin first below.
PATH="$PATH:$HOME/.cargo/bin"
export PATH

NAME=wxread
REPO=https://github.com/sunfmin/$NAME
TARGETS="aarch64-apple-darwin x86_64-apple-darwin"

usage() {
    echo "usage: release.sh build <vX.Y.Z> <outdir> | desc [<text>]" >&2
    exit 2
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
# not what a release is built with. The tap can install missing targets.
toolchain() {
    unset RUSTUP_TOOLCHAIN
    command -v rustup >/dev/null || {
        echo "release: building both arches needs rustup (https://rustup.rs)" >&2
        exit 1
    }
    installed=$(RUSTUP_AUTO_INSTALL=0 rustup target list --installed --toolchain stable 2>/dev/null) || installed=
    for target in $TARGETS; do
        printf '%s\n' "$installed" | grep -qx "$target" && continue
        if [ "${CARGO_NET_OFFLINE:-}" = true ]; then
            echo "release: missing stable target $target. Run rustup target add --toolchain stable $TARGETS" >&2
            exit 1
        fi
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
        echo "release: v$1 is not v$(version), the version in Cargo.toml" >&2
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

case "${1:-}" in
build)
    [ $# -eq 3 ] || usage
    printf '%s\n' "$2" | grep -Eqx 'v[0-9]+\.[0-9]+\.[0-9]+' || {
        echo "release: '$2' is not a version tag vX.Y.Z" >&2
        usage
    }
    build "${2#v}" "$3"
    echo "release: built $NAME ${2#v}, universal, in $3"
    ;;
desc)
    [ $# -le 2 ] || usage
    text=$(desc)
    [ $# -eq 1 ] || text=$2
    check_desc "$text"
    printf '%s\n' "$text"
    ;;
*) usage ;;
esac
