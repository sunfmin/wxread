# An Opus voice message is decoded by opus-pure, to the WAV a SILK one is

WeChat for Mac 4.x keeps newer voice messages as Opus, not SILK, in a container of its own: `#!OPUS_RAW_V1`, a byte for the rate (0 to 4: 8, 12, 16, 24, 48 kHz), one for the channels, a zero, then each Opus packet after its length in two bytes, the low one first; a length of 0 is a packet lost. `wxread voice` decodes it in the process, as 0007 decodes SILK, to the same WAV: 16-bit mono PCM at 24 kHz, a rate Opus decodes to directly, so nothing is resampled here and an answer reads the same whichever codec WeChat used.

The layout is as two independent implementations have it (agent-wechat's decoder, free-asr's encoder for WeChat's input method), and it fits a real message seen on 2026-12-09: after the magic `02 01 00 f6 00`, 16 kHz mono and a first packet of 246 bytes; 232,100 bytes for 28,480 ms, which is 1,424 packets of 20 ms at 64 kb/s.

The decoder is the crate opus-pure (BSD-3-Clause), from crates.io: pure Rust with no dependency of its own, it takes packets from memory, so it needs none of the vendoring silk did. Bindings to libopus were not taken: they add a C build for both macOS architectures.

## Consequences

- The container is read by the pure crate `wxread-voice`; the effect crate only hands its packets to the decoder.
- `--raw` answers as `format` what the sound's first bytes say, by the same rule as `file get`'s `content_type`, and null when they do not say: it no longer answers "silk" for what is not.
- A last packet cut short is left out and the rest decoded, as the SILK decoder does.
