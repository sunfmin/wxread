# wxread

An agent CLI that reads WeChat for Mac 4.x directly, and changes it only
when told to. Each command prints one JSON object, and every failure names
its fix. `wxread --help` is the manual, and the one list of what it reads
and does.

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

### On Windows

In PowerShell, as the Windows user that runs WeChat:

```powershell
& ([scriptblock]::Create((irm https://atomgit.com/sunfminag/homebrew-tap/releases/download/latest/install.ps1))) wxread
```

It needs neither GitHub nor a proxy. It takes the newest Windows release
from AtomGit, checks it against the release's `SHA256SUMS`, puts the real
`wxread.exe` in `%USERPROFILE%\.local\bin` and adds that folder to your PATH.
Open a new terminal, and `wxread --version` answers there. Running it again
changes nothing until a newer version is out. The script has one home,
[sunfminag/homebrew-tap](https://atomgit.com/sunfminag/homebrew-tap), and
`irm ... | iex` with no tool named installs wxread and kith-and-kin both.

Next, the keys: `wxread keys --help` says how to capture them, with WeChat
left running at its QR login screen. Save its answer to a file outside any
repository and pass that file with `--keys <file>`. Keep the keys out of
commits and never paste them into a chat or an issue.

**For an AI agent**: a skill that sends an agent to `wxread --help` installs
with:

```sh
npx skills add sunfmin/wxread
```

wxread is licensed under Apache-2.0 ([ADR 0001](docs/adr/0001-macos-only-and-apache-2.md)).
The formats are as [wechat-cli](https://github.com/huohuoer/wechat-cli) and
wechat-decrypt (both Apache-2.0) found them. Voice messages are decoded by
silk-decoder-rs (MIT), vendored in [crates/silk](crates/silk)
([ADR 0007](docs/adr/0007-voice-is-decoded-in-process.md)), and opus-pure
(BSD-3-Clause,
[ADR 0020](docs/adr/0020-an-opus-voice-message-is-decoded-by-opus-pure.md)),
and encoded as MP3, when asked, by chelys-mp3 (MIT,
[ADR 0021](docs/adr/0021-an-mp3-is-encoded-in-process-by-chelys.md)).

## Developing

See [AGENTS.md](AGENTS.md) for how the director uses `ringmaster` and
[`./gate.sh`](gate.sh) for the checks and their prerequisites. Terms are in
[GLOSSARY.md](GLOSSARY.md), decisions in [docs/adr](docs/adr).

## Cutting a release

Only when the owner asks for a release, run `sendoff plan wxread`. Review
the commits, version, order and any refusals, then run `sendoff run <plan id>`
([ADR 0023](docs/adr/0023-sendoff-releases-wxread.md)).

The tag starts [`.github/workflows/release.yml`](.github/workflows/release.yml),
which publishes the macOS, Linux and Windows archives for arm64 and x86_64.
At the same tag, [sunfmin/homebrew-tap](https://github.com/sunfmin/homebrew-tap)
runs [`packaging/release.sh`](packaging/release.sh) to build the universal
macOS binary, then signs, notarizes and publishes it for Homebrew.
