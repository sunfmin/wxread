# macOS only, under Apache-2.0

ADR 0023 supersedes the choice of release platforms. The license stands.

wxread reads WeChat for Mac 4.x's own databases and files, which exist only on a Mac where WeChat is logged in, so it is built and released for macOS alone (arm64 and x86_64, through Homebrew): the one departure from the five platforms (macOS, Linux and Windows) every other agent CLI here is released for. A Linux or Windows build would have nothing to read, and WeChat for Windows keeps its data in another layout under other keys. It is licensed Apache-2.0, the license of wechat-cli and wechat-decrypt, whose findings about the formats it builds on and credits.

## Consequences

- No Scoop manifest and no Linux or Windows job in the release; the tests run on macOS too.
- Supporting WeChat for Windows was a new decision, and it was later taken: `wxread keys`, `doctor` and the reading commands build and run against WeChat for Windows 4.2.1, whose data layout and key capture differ and live under their own code paths (ADR 0022). This did not change wxread's released targets — the Homebrew build and the macOS-only release stand; it added Windows as a supported system the same sources cross-build for.
