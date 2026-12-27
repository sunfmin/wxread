# sendoff releases wxread

This supersedes the release platforms in ADR 0001. The tag serves two
workflows. Removing it after one fails can break the other or leave a
published version without its source.

Only when the owner asks for a release, run `sendoff plan wxread`. Review the commits, version, order and any refusals, then run `sendoff run <plan id>`. Resume an interrupted run with the same id.

sendoff sets the workspace version in `Cargo.toml` and `Cargo.lock`, gates
the commit and pushes it with the tag. It dispatches the tap workflow,
verifies the signed archive and checks the local installation.

## What each workflow publishes

- `.github/workflows/release.yml` publishes the macOS, Linux and Windows archives for arm64 and x86_64 and their `SHA256SUMS` here. These macOS archives are unsigned.
- `packaging/release.sh build vX.Y.Z OUT` writes a universal macOS binary and a Homebrew formula. The gate checks both offline with `sendoff check`. The tap calls the same build, signs and notarizes the binary, and publishes the archive and formula.

## Consequences

The workflows can run together. The tap's mirror waits for `SHA256SUMS`.
Check the six archives here as well as the Homebrew release.

sendoff retries the tap workflow only. Keep `workflow_dispatch` here for
a build that GitHub gave no runner. Before repeating it, check that no
job that ran failed, the tag still names the reviewed commit and this
repository has yet to publish the archives.
