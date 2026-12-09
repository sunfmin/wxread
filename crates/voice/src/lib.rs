//! What `wxread voice` decides of a voice message: the message id it was
//! given, what its sound is kept as and the packets of an Opus one, what it
//! is written as (a WAV, an MP3, or as WeChat keeps it), the WAV its decoded
//! samples are written as and how long they last, and each refusal with its
//! fix. The effect crate reads the databases, decodes the sound
//! (docs/adr/0007-voice-is-decoded-in-process.md,
//! docs/adr/0020-an-opus-voice-message-is-decoded-by-opus-pure.md), encodes
//! an MP3 (docs/adr/0021-an-mp3-is-encoded-in-process-by-chelys.md) and
//! writes the file; nothing here reads or writes.

use wxread_media::{OPUS_RAW, content_type};

/// The options of `wxread voice`.
pub const OUT_FLAG: &str = "--out";
pub const RAW_FLAG: &str = "--raw";
pub const FORMAT_FLAG: &str = "--format";

/// The rate a voice message is decoded at, and the WAV plays at: WeChat
/// records its SILK at 24 kHz, and Opus decodes to any of its rates.
pub const SAMPLE_RATE: u32 = 24_000;

/// The format of the decoded sound: 16-bit mono PCM in a WAV, which every
/// player plays.
pub const WAV: &str = "wav";

/// The format of the sound encoded for its size: MPEG-2 Audio Layer III,
/// mono, at [`SAMPLE_RATE`] and [`MP3_KBPS`], which every player plays.
pub const MP3: &str = "mp3";

/// The bitrate of an MP3, in kb/s: speech stays clear at it, where at 40
/// kb/s it is heard to lose (docs/adr/0021-an-mp3-is-encoded-in-process-by-chelys.md).
pub const MP3_KBPS: u32 = 48;

/// What a voice message is written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// Decoded, as a [`WAV`].
    Wav,
    /// Decoded, then encoded as an [`MP3`].
    Mp3,
    /// As WeChat keeps it, byte for byte.
    Raw,
}

/// What `--format` (`format`) and `--raw` (`raw`) ask the sound to be
/// written as, or what fixes them: a WAV unless told.
pub fn written(format: Option<&str>, raw: bool) -> Result<Written, String> {
    match (format, raw) {
        (None, false) => Ok(Written::Wav),
        (None, true) => Ok(Written::Raw),
        (Some(format), true) => Err(format!(
            "{FORMAT_FLAG} {format} and {RAW_FLAG} were both passed: {RAW_FLAG} writes the sound as WeChat keeps it, undecoded, and {FORMAT_FLAG} what it is decoded to; pass one of them"
        )),
        (Some(WAV), false) => Ok(Written::Wav),
        (Some(MP3), false) => Ok(Written::Mp3),
        (Some(format), false) => Err(format!(
            "{format} is not a format a voice message is written as: pass {FORMAT_FLAG} {WAV} or {FORMAT_FLAG} {MP3}, or {RAW_FLAG} for the sound as WeChat keeps it"
        )),
    }
}

/// The format WeChat keeps `sound` in, by its first bytes: "silk", "opus",
/// or another audio's; None when they do not say.
pub fn raw_format(sound: &[u8]) -> Option<&'static str> {
    content_type(sound).strip_prefix("audio/")
}

/// After [`OPUS_RAW`], before the first packet: the rate's index (8, 12, 16,
/// 24, 48 kHz), the channels and a zero. None is needed to decode: each Opus
/// packet says its own, and decodes to the rate and channels asked for.
const OPUS_HEADER: usize = 3;

/// The Opus packets of `sound`, each kept after its length (two bytes, the
/// low one first), an empty one a packet lost; None when `sound` is not
/// WeChat's Opus. A last packet cut short is left out, as SILK's is.
pub fn opus_packets(sound: &[u8]) -> Option<Vec<&[u8]>> {
    let mut rest = sound.strip_prefix(OPUS_RAW)?.get(OPUS_HEADER..).unwrap_or_default();
    let mut packets = Vec::new();
    while let Some((len, after)) = rest.split_first_chunk::<2>() {
        let Some((packet, next)) = after.split_at_checked(usize::from(u16::from_le_bytes(*len)))
        else {
            break;
        };
        packets.push(packet);
        rest = next;
    }
    Some(packets)
}

/// The server id `text` names a message by, or what fixes it.
pub fn message_id(text: &str) -> Result<i64, String> {
    match text.parse::<i64>() {
        Ok(id) if id > 0 => Ok(id),
        _ => Err(format!(
            "{text} is not a message id: pass the id of a voice message as `wxread messages` answers it, a number such as 7234567890123456789"
        )),
    }
}

/// How long `samples` samples last at `rate` Hz, in milliseconds, rounded
/// down; None for a rate of 0.
pub fn duration_ms(samples: usize, rate: u32) -> Option<u64> {
    if rate == 0 {
        return None;
    }
    u64::try_from(samples).ok()?.checked_mul(1000)?.checked_div(u64::from(rate))
}

/// `pcm`, 16-bit mono samples at `rate` Hz, as a WAV file; None when there
/// are more than a WAV holds (4 GiB).
pub fn wav(pcm: &[i16], rate: u32) -> Option<Vec<u8>> {
    let data = u32::try_from(pcm.len()).ok()?.checked_mul(2)?;
    let riff = data.checked_add(36)?;
    let byte_rate = rate.checked_mul(2)?;
    let mut out = Vec::with_capacity(usize::try_from(riff).ok()?.checked_add(8)?);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    // PCM, one channel.
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    // Two bytes a frame, sixteen bits a sample.
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in pcm {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    Some(out)
}

/// What fixes a run with no `--out`.
pub fn no_out() -> String {
    format!(
        "no file to write was named: pass {OUT_FLAG} <path>, where the voice message is written (a WAV; with {FORMAT_FLAG} {MP3}, an MP3; with {RAW_FLAG}, the SILK or Opus as WeChat keeps it)"
    )
}

/// What fixes a message `id` that chat `chat` of `account` does not have.
pub fn no_such_message(id: i64, chat: &str, account: &str) -> String {
    format!(
        "chat {chat} of account {account} has no message {id}: pass the id of one of its voice messages, as `wxread messages --chat {chat}` answers it"
    )
}

/// What fixes a message `id` of `chat` that is of kind `kind`, not voice.
pub fn not_a_voice(id: i64, chat: &str, kind: &str) -> String {
    format!(
        "message {id} of chat {chat} is {kind}, not voice: pass the id of a message `wxread messages --chat {chat}` answers as \"kind\": \"voice\""
    )
}

/// What fixes a voice message `id` of `chat` whose sound no media database
/// of `account` holds.
pub fn no_sound(id: i64, chat: &str, account: &str) -> String {
    format!(
        "no media database of account {account} holds the sound of voice message {id} of chat {chat}: WeChat has not downloaded it, or has cleared it; play it once in WeChat on this Mac, so WeChat keeps it, and run this again"
    )
}

/// What fixes a voice message `id` of `chat` whose `sound` is neither SILK
/// nor Opus, or does not decode: `why` the decoder's reason.
pub fn undecodable(id: i64, chat: &str, sound: &[u8], why: &str) -> String {
    let codec = if sound.starts_with(OPUS_RAW) { "Opus" } else { "SILK" };
    format!(
        "the sound of voice message {id} of chat {chat} does not decode as {codec} ({why}): pass {RAW_FLAG} to write it as WeChat keeps it"
    )
}

/// What fixes a file `path` that could not be written, as the system said.
pub fn unwritable(path: &str, why: &str) -> String {
    format!(
        "{path} cannot be written ({why}): pass {OUT_FLAG} a path in a directory that exists and may be written"
    )
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_message_id_is_a_positive_number() {
        assert_eq!(message_id("7234567890123456789"), Ok(7_234_567_890_123_456_789));
        for bad in ["", "0", "-3", "abc", "1.5"] {
            assert!(message_id(bad).unwrap_err().contains("wxread messages"), "{bad}");
        }
    }

    #[test]
    fn a_voice_is_a_wav_unless_told_and_never_both_raw_and_a_format() {
        assert_eq!(written(None, false), Ok(Written::Wav));
        assert_eq!(written(Some("wav"), false), Ok(Written::Wav));
        assert_eq!(written(Some("mp3"), false), Ok(Written::Mp3));
        assert_eq!(written(None, true), Ok(Written::Raw));
        for format in ["mp3", "wav"] {
            let error = written(Some(format), true).unwrap_err();
            assert!(error.contains("--raw") && error.contains("pass one of them"), "{error}");
        }
        let error = written(Some("ogg"), false).unwrap_err();
        assert!(error.contains("--format wav or --format mp3"), "{error}");
    }

    #[test]
    fn a_duration_is_its_samples_over_the_rate() {
        assert_eq!(duration_ms(28_800, SAMPLE_RATE), Some(1200));
        assert_eq!(duration_ms(23_999, SAMPLE_RATE), Some(999));
        assert_eq!(duration_ms(1, 0), None);
    }

    #[test]
    fn the_raw_format_is_what_the_sounds_first_bytes_say() {
        assert_eq!(raw_format(b"\x02#!SILK_V3"), Some("silk"));
        assert_eq!(raw_format(b"#!OPUS_RAW_V1\x02\x01\0"), Some("opus"));
        assert_eq!(raw_format(b"%PDF"), None);
    }

    #[test]
    fn an_opus_sounds_packets_are_read_by_their_lengths() {
        let long = [7; 0x0102];
        let sound = [b"#!OPUS_RAW_V1\x02\x01\0\x02\0ab\0\0\x02\x01", &long[..]].concat();
        let packets = vec![&b"ab"[..], b"", &long];
        assert_eq!(opus_packets(&sound), Some(packets.clone()));
        // Cut short: in the last packet, in its length, in the header.
        assert_eq!(opus_packets(&sound[..sound.len() - 1]), Some(packets[..2].to_vec()));
        assert_eq!(opus_packets(&sound[..23]), Some(packets[..2].to_vec()));
        assert_eq!(opus_packets(&sound[..14]), Some(vec![]));
        assert_eq!(opus_packets(b"\x02#!SILK_V3"), None);
    }

    proptest! {
        #[test]
        fn a_wav_holds_its_samples_after_a_header_that_says_them(
            pcm in proptest::collection::vec(any::<i16>(), 0..2000),
            rate in 8_000u32..48_000,
        ) {
            let wav = wav(&pcm, rate).unwrap();
            let u32_at = |at: usize| u32::from_le_bytes(wav[at..at + 4].try_into().unwrap());
            let u16_at = |at: usize| u16::from_le_bytes(wav[at..at + 2].try_into().unwrap());
            prop_assert_eq!(&wav[..4], b"RIFF");
            prop_assert_eq!(u32_at(4) as usize, wav.len() - 8);
            prop_assert_eq!(&wav[8..16], b"WAVEfmt ");
            prop_assert_eq!((u16_at(20), u16_at(22)), (1, 1));
            prop_assert_eq!(u32_at(24), rate);
            prop_assert_eq!(u32_at(28), rate * 2);
            prop_assert_eq!((u16_at(32), u16_at(34)), (2, 16));
            prop_assert_eq!(&wav[36..40], b"data");
            prop_assert_eq!(u32_at(40) as usize, pcm.len() * 2);
            let samples: Vec<i16> =
                wav[44..].chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
            prop_assert_eq!(samples, pcm);
        }
    }
}
