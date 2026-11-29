# wxread

An agent CLI that reads WeChat for Mac 4.x directly: chats, contacts, every
message kind, favorites, files and voice, and the Moments WeChat has
loaded; and, only when told to, leaves groups through WeChat's own window.
Each command prints one JSON object, and every failure names its fix.
`wxread --help` is the manual.

```sh
wxread doctor                               # what it found, and the fix of everything missing
wxread --keys <file> chats                  # the account's chats, newest first
wxread --keys <file> chats --query amy      # find a chat by its name, and its id
wxread --keys <file> chats --with <id> --with <id>
                                            # the groups holding them both, smallest first
wxread --keys <file> articles               # what official accounts sent, newest first
wxread --keys <file> contacts --query amy   # find a contact, and its id
wxread --keys <file> group <n>@chatroom     # a group's notice and members
wxread --keys <file> messages --chat <id>   # a chat's messages, each as its kind
wxread --keys <file> moments --contact <id> # the Moments WeChat loaded, with likes and comments
wxread --keys <file> search crag            # messages across every chat that hold a text
wxread --keys <file> favorites              # what the account saved (收藏), each as its kind
wxread --keys <file> file get <id> --out <path>  # a message's, a note's, a favorite's or a Moment's file, as it is
wxread --keys <file> avatar <id> --out <path>    # a contact's avatar
wxread --keys <file> voice <id> --chat <id> --out v.wav
                                            # a voice message that plays
wxread --keys <file> group leave <n>@chatroom... [--dry-run | --yes]
                                            # leave groups, one after another, each chat told by its member count and messages; only with --yes
wxread --help                               # the whole manual; -h one screen
```

## Install

```sh
brew install sunfmin/tap/wxread
```

`wxread --version` prints the release you have. The keys of WeChat's
databases are the one thing the installer cannot get: `wxread keys --help`
says how, and when macOS refuses, `wxread resign --help` says how to let it.

**For an AI agent**: a skill that sends an agent to `wxread --help` installs
with:

```sh
npx skills add sunfmin/wxread
```

macOS only, Apache-2.0 ([ADR 0001](docs/adr/0001-macos-only-and-apache-2.md)).
The formats are as [wechat-cli](https://github.com/huohuoer/wechat-cli) and
wechat-decrypt (both Apache-2.0) found them. Voice messages are decoded by
silk-decoder-rs (MIT), vendored in [crates/silk](crates/silk)
([ADR 0007](docs/adr/0007-voice-is-decoded-in-process.md)).

## Developing

`./gate.sh` decides whether a change may land, run where the change is made: `cargo fmt
--check`, `docfit check`, `truefit contract`, `./verify.sh` (Flux over the pure
crates, each of which must report `0 trusted; 0 ignored`, as `./flux-summary.sh`
reads it; `./flux-summary-test.sh` tests that reading), `cargo clippy -D
warnings` and `slimfit check` (the tests). It
runs on rustup's `nightly-2026-11-23` and needs the checker Cargo.toml pins:

- cargo-flux, from the Flux revision pinned there, with the fixpoint and z3
  pinned there: Homebrew's `sunfmin/tap/flux-toolchain` ships all three (each
  release names the revision it is built from)
- cargo-nextest: `cargo install cargo-nextest --locked`
- slimfit, truefit, docfit: Homebrew's `sunfmin/tap/<name>`

`./verify.sh` names the one to install when one is missing or another build.
Each pure crate is listed in `verify.sh`'s `PURE`: a new one is added there,
or Flux never checks it. Terms are in [GLOSSARY.md](GLOSSARY.md), decisions
in [docs/adr](docs/adr). A new ADR takes the next free number; the gate
refuses two that share one (`./adr-numbers.sh`).

## Cutting a release

factorium cuts it: [`[cut]`](factorium.toml) runs `packaging/release.sh cut
v<X.Y.Z>`, which writes the version to `Cargo.toml`, commits and tags it,
builds it, pushes the tag and runs the release workflow of
[`sunfmin/homebrew-tap`](https://github.com/sunfmin/homebrew-tap), the one
place that holds the signing identity. That workflow runs

```sh
packaging/release.sh build v<X.Y.Z> <outdir>   # one universal binary, and wxread.rb with @URL@ and @SHA256@
```

at the tag, signs, notarizes and publishes the binary, and fills the formula
in as the tap's `Formula/wxread.rb`. A run that fails or does not finish
fails the cut and takes its tag away; `packaging/release.sh` says the rest.
