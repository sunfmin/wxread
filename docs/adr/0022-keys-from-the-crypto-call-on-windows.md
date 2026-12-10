# On Windows the keys are captured from the same crypto call, hooked in Weixin.dll by signature

`wxread keys` answers each WeChat database's key on Windows as it does on macOS (ADR 0005): Frida attaches to the running WeChat and hooks the AES key setup SQLCipher decrypts pages through, and a candidate key is answered for a database only when that database's first-page HMAC recomputes from it. The proof is the same pure crate `wxread-crack`, and the hook emits the same `{"wxkey": <hex>}` line, so driver and reader are unchanged. Only where the crypto call is, and what it takes to attach, differ.

## Why the hook is on Weixin.dll, found by signature

WeChat for Windows 4.2.1 statically links SQLCipher and BoringSSL into `Weixin.dll`, symbols stripped. There is no CommonCrypto to hook, a passive hook on `BCrypt*` captured nothing, and the module exports no crypto or SQLite name.

BoringSSL hands the raw key to `aesni_set_encrypt_key(userKey, bits, AES_KEY*)` for each page cipher, and that function's entry has a stable byte pattern. The hook scans the executable ranges of `Weixin.dll` for it rather than a build offset, so an update that does not rewrite the function needs no code change; a measured scan found it once and only once. The hook is `crates/cli/src/capture/hook_windows.js`.

The key is caught only while a database is decrypted, so, as on macOS, the capture runs for a window while the person browses WeChat. A memory scan was disproven: on 4.2 the key is resident in no form a scan finds.

## Why Windows takes neither root nor a re-signed copy

Frida attaches to a process the same user owns, so `keys` runs as WeChat's user, unelevated and unre-signed. The failure messages name `wxread keys`, not `sudo wxread keys`, and a refused attach points at running as WeChat's user. `keys` still runs a pinned Frida through uv and refuses without it, naming the fix.

## Why the process is the one Weixin.exe that loads Weixin.dll

WeChat runs several `Weixin.exe` processes (main, GPU, network, crashpad). Only the main one loads `Weixin.dll` and runs the codec; `find_wechat` (`crates/cli/src/memory.rs`, via Toolhelp32) returns that one.

## Consequences

- A database WeChat did not decrypt during the window is not in the answer; browsing it and running `keys` again captures it, as on macOS.
- The hooked function, its signature and the Frida pin are WeChat for Windows 4.2.1's. A WeChat that rewrites the key setup is a new decision; the scan fails loudly, reporting the function not found, rather than hooking the wrong place.
