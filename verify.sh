#!/bin/sh
# Checks the pure crates' refinement types with Flux
# (docs/adr/0002-pure-crates-checked-by-flux.md).
# Needs `cargo-flux`, `fixpoint` and `z3` installed, each the one Cargo.toml
# pins: it refuses to check with any other.
#
#   ./verify.sh                 check every pure crate
#   ./verify.sh positive        check the functions whose path contains a name
set -e
cd "$(dirname "$0")"
# The pure crates: every one is checked, none is taken on trust. A new pure
# crate is added here, or Flux never checks it.
PURE="wxread-keys wxread-sqlcipher wxread-crack wxread-resign wxread-schema wxread-answer wxread-contacts wxread-chats wxread-media wxread-xml wxread-messages wxread-articles wxread-favorites wxread-moments wxread-search wxread-voice wxread-doctor wxread-account wxread-leave wxread-watch"
# cargo-flux is Homebrew's sunfmin/tap/flux-toolchain, put first so no
# cargo-flux an older install left in ~/.cargo/bin is the one run. Its
# fixpoint and z3 are the ones it ships, in its sysroot, where Flux finds
# them: those are asked their versions, never a fixpoint or z3 on the PATH.
# cargo-flux re-invokes `cargo +<its nightly>`, which only rustup's cargo
# understands, and rustup needs some toolchain to start from.
formula=sunfmin/tap/flux-toolchain
brew=$(command -v brew 2>/dev/null) || brew=
[ -n "$brew" ] || for b in "$HOME/homebrew/bin/brew" /opt/homebrew/bin/brew; do
    [ -x "$b" ] && brew=$b && break
done
flux_prefix=$([ -n "$brew" ] && "$brew" --prefix "$formula" 2>/dev/null) || flux_prefix=
flux_bin=${flux_prefix:+$flux_prefix/bin}
checkers=${flux_prefix:+$flux_prefix/libexec/sysroot/bin/}
PATH="${flux_bin:+$flux_bin:}$HOME/.cargo/bin:$PATH"
: "${RUSTUP_TOOLCHAIN:=$(rustup toolchain list | head -1 | cut -d' ' -f1)}"
export PATH RUSTUP_TOOLCHAIN
# The checker is the pinned one, or nothing is checked: another build of it
# can pass or fail the same tree differently. Each tool is asked what it is:
# cargo-flux reports the first seven digits of its Flux revision, fixpoint its
# version and commit, z3 its version.
flux_rev=$(sed -n 's/^flux-rs = .*rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml)
fixpoint_pin=$(sed -n 's/^fixpoint = "\(.*\)"$/\1/p' Cargo.toml)
z3_pin=$(sed -n 's/^z3 = "\(.*\)"$/\1/p' Cargo.toml)
if [ -z "$flux_rev" ] || [ -z "$fixpoint_pin" ] || [ -z "$z3_pin" ]; then
    echo "verify: Cargo.toml must pin the Flux revision, fixpoint and z3, and one of them is not read from it" >&2
    exit 1
fi
flux_is=$(cargo flux --version 2>/dev/null | cut -d' ' -f2) || true
fixpoint_is=$("${checkers}fixpoint" --version 2>/dev/null | sed -n 's/^fixpoint //p') || true
z3_is=$("${checkers}z3" --version 2>/dev/null | sed -n 's/^Z3 version \([^ ]*\).*/\1/p') || true
pinned=yes
case "$flux_is" in
"") pinned= ;;
*) case "$flux_rev" in "$flux_is"*) ;; *) pinned= ;; esac ;;
esac
if [ -z "$pinned" ]; then
    cat >&2 <<MSG
verify: cargo-flux is built from Flux ${flux_is:-(nothing reported)}, and Cargo.toml pins $flux_rev. Install the pinned one:
    Homebrew's $formula, the release built from $flux_rev
MSG
fi
if [ "$fixpoint_is" != "$fixpoint_pin" ]; then
    pinned=
    cat >&2 <<MSG
verify: fixpoint is ${fixpoint_is:-(nothing reported)}, and Cargo.toml pins $fixpoint_pin. Install the pinned one:
    Homebrew's $formula, the release that ships it
MSG
fi
if [ "$z3_is" != "$z3_pin" ]; then
    pinned=
    cat >&2 <<MSG
verify: z3 is ${z3_is:-(nothing reported)}, and Cargo.toml pins $z3_pin. Install the pinned one:
    Homebrew's $formula, the release that ships it
MSG
fi
[ -n "$pinned" ] || exit 1
packages=$(for p in $PURE; do printf -- '-p %s ' "$p"; done)
case "${1:-}" in
"" | -*) ;;
*)
    only="--only-check=def:$1"
    shift
    set -- "$only" "$@"
    ;;
esac
# shellcheck disable=SC2086
exec cargo flux $packages "$@"
