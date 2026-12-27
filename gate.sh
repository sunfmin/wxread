#!/usr/bin/env bash
# The director runs this once before pushing main.
# Besides rustup it needs cargo-flux (./verify.sh names the one to install),
# cargo-nextest (`cargo install cargo-nextest --locked`) and slimfit, truefit,
# docfit and sendoff (Homebrew's `sunfmin/tap/<name>`).
set -euo pipefail
cd "$(dirname "$0")"

# It runs on rustup's nightly, the one cargo-flux is built for,
# whatever the shell that started it has on its PATH: a Homebrew `cargo` ahead
# of rustup's breaks when Homebrew moves a library under it. The release
# builds on stable, where Flux's attributes expand to nothing.
PATH="$HOME/.cargo/bin:$PATH"
RUSTUP_TOOLCHAIN=nightly-2026-11-23
export PATH RUSTUP_TOOLCHAIN

cargo fmt --all --check

# Check document budgets and each stand-in's contract.
docfit check
truefit contract

# Catch duplicate ADR numbers, including ones chosen in parallel.
./adr-numbers-test.sh >/dev/null
./adr-numbers.sh

# Check the universal binary and formula offline.
sendoff_min=0.1.0
sendoff_said=$(sendoff --version 2>&1) || sendoff_said="no sendoff: $sendoff_said"
sendoff_has=$(printf '%s\n' "$sendoff_said" | sed -nE 's/^sendoff ([0-9]+\.[0-9]+\.[0-9]+)(\+.*)?$/\1/p')
if [ "$(printf '%s\n' "$sendoff_min" "$sendoff_has" | sort -t. -k1,1n -k2,2n -k3,3n | sed -n 1p)" != "$sendoff_min" ]; then
  echo "gate: 'sendoff check' needs sendoff $sendoff_min or newer, got '$sendoff_said'. Run brew upgrade sunfmin/tap/sendoff (or brew install sunfmin/tap/sendoff)." >&2
  exit 1
fi
sendoff check

# What release.yml runs to publish a tag's release: it ends published, never
# a draft, whatever a failed cut left.
./packaging/publish-release-test.sh >/dev/null

# A cut that fails takes back the tag it pushed and that tag's release, so a
# retry starts from neither.
./packaging/release-test.sh >/dev/null

# The gate's reading of Flux's summaries is itself tested.
./flux-summary-test.sh >/dev/null

# Flux runs first, alone: beside the tests it shares the cores, and its time
# measures them. A solver query past twenty seconds fails naming its function
# (`-Ffixpoint-timeout`), it checks on past an error so one run names every
# slow function (`-Fcatch-bugs`), and it reports the slowest (`-Ftimings`).
# Every function of every pure crate is checked: Flux's summary of each one
# must say `0 trusted; 0 ignored` (./flux-summary.sh reads it).
FLUXFLAGS="-Ftimings -Ffixpoint-timeout=20 -Fcatch-bugs -Flog-dir=$PWD/target/flux-log"
export FLUXFLAGS
flux_log=$(mktemp)
trap 'rm -f "$flux_log"' EXIT
./verify.sh --message-format=json-render-diagnostics >"$flux_log" 2>&1 && flux_status=0 || flux_status=$?
awk '!/^\{/' "$flux_log" >&2
[ "$flux_status" -eq 0 ] || exit "$flux_status"
# shellcheck disable=SC2046
./flux-summary.sh "$flux_log" $(sed -n 's/^PURE="\(.*\)"$/\1/p' verify.sh)

cargo clippy --workspace --all-targets --quiet -- -D warnings

# The tests, through slimfit: it runs them as nextest does (which holds each
# test to the limit .config/nextest.toml gives), measured, and fails on a
# change that grows the code past its baseline or leaves lines untested.
slimfit check
