# On Windows the keys are captured from the same crypto call, hooked in Weixin.dll by signature

`wxread keys` answers each WeChat database's key on Windows the same way it does on macOS (ADR 0005): it attaches Frida to the running WeChat, hooks the AES key setup SQLCipher decrypts pages through, takes each AES-256 key it sees as a candidate, and answers a candidate for a database only when that database's first-page HMAC recomputes from it. The proof is the same pure crate `wxread-crack`, and the hook emits the same `{"wxkey": <hex>}` line its driver reads, so the driver and the reader are unchanged across the two systems. Only two things differ, and both are forced by how WeChat for Windows is built: where the crypto call is, and what it takes to attach.

## Why the hook is on Weixin.dll, found by signature

WeChat for Windows 4.2.1 statically links SQLCipher and its crypto (BoringSSL) into `Weixin.dll` with the symbols stripped. There is no CommonCrypto to hook as on macOS, no CNG system call to watch (a passive hook on `BCrypt*` captured nothing), and the module exports no crypto or SQLite name — the key never crosses a call wxread can name. It does cross one call wxread can find: BoringSSL hands the raw key to `aesni_set_encrypt_key(userKey, bits, AES_KEY*)` for each page cipher, and that function's entry has a stable byte pattern. The hook scans the executable ranges of `Weixin.dll` for that signature rather than a build offset, so a WeChat update that does not rewrite the function is captured without a code change; a measured scan found it once and only once. The hook and its locator are `crates/cli/src/capture/hook_windows.js`.

The key is caught the same instant and no other: only while a database is being decrypted. As on macOS, the capture runs for a window while the person browses WeChat, and can be run again. A memory scan was disproven here too — on 4.2 the key is resident in no form a scan finds, only the salts and decrypted pages are.

## Why Windows takes neither root nor a re-signed copy

On Windows Frida attaches to a process the same user owns, so `keys` needs no elevation and no re-signed copy: it runs as the user WeChat runs as, with WeChat open and logged in. The macOS reasons for `sudo` and for re-signing (ADR 0005, 0008) are absent, and the failure messages say so — they name `wxread keys`, not `sudo wxread keys`, and a refused attach points at running as WeChat's own user, not at re-signing. `keys` still runs a pinned Frida through uv and refuses without it, naming the fix; it never elevates, prompts or installs.

## Why the process is the one Weixin.exe that loads Weixin.dll

WeChat for Windows runs several `Weixin.exe` processes — the main one and small GPU, network and crashpad helpers. Only the main one loads `Weixin.dll` and runs the SQLCipher codec; the helpers do not, and the signature is not in them. `find_wechat` (`crates/cli/src/memory.rs`, via Toolhelp32) returns the `Weixin.exe` that has `Weixin.dll` loaded, which is that one process.

## Consequences

- A database WeChat did not decrypt during the window is not in the answer; browsing it and running `keys` again captures it. This is expected, not a failure — the same as on macOS.
- The hooked function, its signature, and the Frida pin are WeChat for Windows 4.2.1's. A WeChat that moves or rewrites the key setup, or changes how it drives crypto, is a new decision, not a silent fix; the signature scan fails loudly (it reports the function not found) rather than hooking the wrong place.
