# wxread

An agent CLI that reads WeChat for Mac 4.x directly: chats, contacts, every
message kind, favorites, files and voice, and the Moments WeChat has
loaded; and, only when told to, leaves groups through WeChat's own window.
Each command prints one JSON object, and every failure names its fix.
`wxread --help` is the manual, and the one list of its commands.

```sh
wxread doctor                               # what it found, and the fix of everything missing
wxread --keys <file> chats --query amy      # find a chat by its name, and its id
wxread --keys <file> messages --chat <id>   # a chat's messages, each as its kind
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

[`./gate.sh`](gate.sh) decides whether a change may land, run where the change
is made; its comments say what each step checks and the toolchain it runs on.
Besides rustup it needs cargo-flux ([`./verify.sh`](verify.sh) names the one
to install), cargo-nextest (`cargo install cargo-nextest --locked`) and
slimfit, truefit and docfit (Homebrew's `sunfmin/tap/<name>`). Terms are in
[GLOSSARY.md](GLOSSARY.md), decisions in [docs/adr](docs/adr).

## Cutting a release

factorium cuts it, through [`[cut]`](factorium.toml);
[`packaging/release.sh`](packaging/release.sh) says how.
