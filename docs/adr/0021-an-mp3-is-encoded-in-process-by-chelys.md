# A voice message is written as an MP3, when asked, by chelys in the process

`wxread voice --format mp3` writes the decoded sound as an MP3 rather than a WAV: mono, at the 24 kHz it is decoded at (MPEG-2 Audio Layer III), at 48 kb/s, about an eighth of the WAV's size. A caller that keeps each voice message for good keeps them in a repository, where a WAV is large for what it holds. WAV stays what is written unless told; `--format` and `--raw` together are refused, as one writes the sound decoded and the other as WeChat keeps it.

The encoder runs in the process, as 0007 decodes: no ffmpeg, lame or afconvert, and no decrypted byte on disk but at `--out`. It is the crate chelys-mp3 (MIT), written from ISO/IEC 11172-3 and 13818-3, pure Rust with no unsafe code and no dependency but its own chelys-core. LAME is LGPL and shine (shine-rs) a port of LGPL code, so neither is linked into the one static binary of this Apache-2.0 repository; sori-mp3-enc is GPL-3.0.

Of the permissive encoders that write 24 kHz, three were measured on 10 to 16 s of synthetic Chinese and English speech, decoded by ffmpeg and graded by a PEAQ-based estimate of MUSHRA (0 to 100) at 48 kb/s: chelys 74 to 80, LAME 3.100 itself 74 to 76, rusty_mp3 (Apache-2.0) 53 to 61, oxideav-mp3 (MIT) 50 to 57. At 40 kb/s chelys falls to 65 to 71, and at 32 to 44 to 51, so 48 it is.

## Consequences

- chelys is young (0.0.3, its README calls it experimental): it is pinned with `=`, and a move of the pin is a change of its own, which may change the bytes a message encodes to.
- The same message encodes to the same bytes each time: chelys keeps no state between runs and draws on no randomness, so a caller may name the file by its sha256.
- The stream starts with an Info tag giving the samples a decoder trims, so the MP3 plays as long as the WAV and `duration_ms` is the same for both. The tag names LAME as its encoder, as chelys writes it, since FFmpeg and the players built on it trim only for encoders they know.
- An encoder that panics is a voice that does not encode, answered as an error naming `--raw`, as 0007 answers a decoder's panic.
