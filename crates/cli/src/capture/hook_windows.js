// The Frida hook `wxread keys` runs inside the running WeChat for Windows
// (docs/adr/0007-keys-from-the-crypto-call-on-windows.md).
//
// WeChat for Windows links SQLCipher and its crypto (BoringSSL) statically
// into Weixin.dll with the symbols stripped, and does not keep a database's
// key resident anywhere a memory scan can find it: the raw 32-byte key appears
// only for the instant it is handed to AES to set up a page cipher. So this
// finds BoringSSL's `aesni_set_encrypt_key` in Weixin.dll by the stable
// signature of its entry — not a build-specific offset — and reports the
// 32-byte key of every AES-256 setup as hex. The crack crate proves each one
// against a database's first page before it is answered, so a wrong value is
// never reported.
//
// Win64 ABI: aesni_set_encrypt_key(const u8 *userKey /*rcx=args[0]*/,
//                                  int bits /*edx=args[1]*/,
//                                  AES_KEY *out /*r8=args[2]*/).
//
// The signature is the function's prologue with the jz's relative
// displacement masked out (it is the one byte-run that moves between builds):
//   sub rsp,8 ; mov rax,-1 ; test rcx,rcx ; jz ... ; test r8,r8
const SIGNATURE =
  '48 83 ec 08 48 c7 c0 ff ff ff ff 48 85 c9 0f 84 ?? ?? ?? ?? 4d 85 c0';
const MODULE = 'Weixin.dll';

function locate() {
  const mod = Process.findModuleByName(MODULE);
  if (!mod) return null;
  for (const range of mod.enumerateRanges('r-x')) {
    try {
      const hits = Memory.scanSync(range.base, range.size, SIGNATURE);
      if (hits.length) return hits[0].address;
    } catch (e) {}
  }
  return null;
}

const addr = locate();
if (!addr) {
  // Reported like driver.py's own errors; wxread turns an empty capture with
  // this into a clear "could not find the key routine" rather than a hang.
  send({ locate_error: MODULE + '!aesni_set_encrypt_key not found' });
} else {
  const seen = {};
  Interceptor.attach(addr, {
    onEnter(args) {
      try {
        if (args[1].toInt32() !== 256) return; // AES-256: a 32-byte key
        const bytes = new Uint8Array(args[0].readByteArray(32));
        let hex = '';
        for (let i = 0; i < 32; i++) hex += bytes[i].toString(16).padStart(2, '0');
        if (!seen[hex]) {
          seen[hex] = 1;
          send({ wxkey: hex });
        }
      } catch (e) {}
    },
  });
}

send({ ready: true });
