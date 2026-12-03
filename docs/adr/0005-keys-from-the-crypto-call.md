# The keys are captured from WeChat's crypto calls with Frida, and proved against each database

`wxread keys` answers each WeChat database's key. It attaches Frida to the running WeChat, hooks the CommonCrypto calls SQLCipher decrypts pages through, and takes each AES-256 key it sees as a candidate; a candidate is answered for a database only if that database's first-page HMAC recomputes from it. The hook and its driver are `crates/cli/src/capture/`; the proof is the pure crate `wxread-crack`, the same check `wxread-sqlcipher` makes before it decrypts a page.

## Why not from memory

wxread first scanned WeChat's memory for the SQLCipher key literal. On WeChat for Mac 4.1.x the key is not resident in any form a scan finds, as hex or raw, idle or busy: only the salts and decrypted pages are. The raw key exists only for the instant WeChat hands it to CommonCrypto, which keeps the expanded key schedule, not the key. So the crypto call is the one place to catch it, and a key is seen only while its database is being decrypted: the capture runs for a window while the person browses WeChat, and can be run again.

## Why every key is proved

A captured value is never trusted: a wrong candidate answered would be stored and fail every later read. Proving with the one implementation that also opens the databases means a key `keys` answers and a key that decrypts are proved the same way. A database no candidate opens is left out, never guessed.

## Why keys alone takes root and a third-party tool

wxread answers, never asks, never helps itself, and reaches other systems through their command line (ADR 0002). `keys` departs from this because the domain forces it: on 4.1.x the key cannot be had any other way, only root may attach to WeChat, and attaching is Frida's job, not something to reimplement. So `keys` runs under `sudo` and runs a pinned Frida through uv, refusing without either and naming the fix; it never elevates itself, prompts or installs. Every other command runs unprivileged, with no Frida, on the keys the user stored.

A WeChat signed by Tencent refuses the attach even to root; wxread never disables SIP or touches the installed app, and the fix is a re-signed copy (ADR 0008).

## Consequences

- A database WeChat did not decrypt during the window is not in the answer; browsing it and running `keys` again captures it. This is expected, not a failure.
- The CommonCrypto hook and the Frida pin are WeChat for Mac 4.1.x's; a WeChat that changes how it drives crypto is a new decision, not a silent fix.
