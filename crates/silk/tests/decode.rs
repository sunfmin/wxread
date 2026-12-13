//! The decoder against the SILK SDK's reference C decoder: `tone.silk`
//! (1.2 s of a 440 Hz tone, swelling at 3 Hz, 24 kHz, encoded with the
//! SDK's encoder as WeChat writes it, its leading 0x02 too: `rust-silk
//! encode --tencent`) decodes to the very samples the C decoder answers.

use sha2::{Digest, Sha256};

const TONE: &[u8] = include_bytes!("tone.silk");

#[test]
fn a_wechat_voice_decodes_to_the_reference_decoders_samples() {
    let pcm = silk::decode(TONE, 24_000).expect("decode tone.silk");
    assert_eq!(pcm.len(), 28_800, "1.2 s at 24 kHz");
    let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        // `rust-silk decode -i tone.silk -o tone.pcm`: the C decoder's.
        "e155bd2c1622b94428fd3f3574e34fd0e99bcf0ffdbf370711c5f38c957e6168"
    );
}

#[test]
fn what_is_not_silk_decodes_to_nothing() {
    for bytes in [&b""[..], b"#!AMR\n", b"\x02#!SILK_V3"] {
        assert_eq!(
            silk::decode(bytes, 24_000),
            Err(silk::SilkError::InvalidOrEmptySilkFile),
            "{bytes:?}"
        );
    }
    assert_eq!(silk::decode(TONE, 96_000), Err(silk::SilkError::InvalidSampleRate));
}

/// `tone.silk` with its `k`th packet replaced by `replaced`.
fn with_packet(k: usize, replaced: &[u8]) -> Vec<u8> {
    const HEADER: usize = b"\x02#!SILK_V3".len();
    let mut out = TONE[..HEADER].to_vec();
    let (mut i, mut j) = (HEADER, 0);
    while let Some(&[lo, hi]) = TONE.get(i..i + 2) {
        let n = i16::from_le_bytes([lo, hi]) as usize;
        let packet = if j == k { replaced } else { &TONE[i + 2..i + 2 + n] };
        out.extend((packet.len() as i16).to_le_bytes());
        out.extend(packet);
        (i, j) = (i + 2 + n, j + 1);
    }
    out
}

/// `tone.silk` with its `k`th packet replaced by one past the range
/// coder's 1024 bytes, which the decoder takes as lost.
fn with_packet_lost(k: usize) -> Vec<u8> {
    with_packet(k, &[0u8; 1025])
}

#[test]
fn the_voice_carries_on_through_a_lost_packet() {
    const FRAME: usize = 480; // 20 ms at 24 kHz, one packet's
    let clean = silk::decode(TONE, 24_000).unwrap();
    let rms =
        |s: &[i16]| (s.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / s.len() as f64).sqrt();
    for k in [20, 40] {
        let pcm = silk::decode(&with_packet_lost(k), 24_000).unwrap();
        assert_eq!(pcm.len(), clean.len() - FRAME, "packet {k}'s frame is dropped");
        // The packet after the loss is joined to the frame concealed in its
        // place: its first 2 ms keep the tone's level rather than fading in
        // from silence (about 1/3 of it concealed, 1/65 were nothing concealed).
        let after = rms(&pcm[k * FRAME..k * FRAME + 48]);
        let unlost = rms(&clean[(k + 1) * FRAME..(k + 1) * FRAME + 48]);
        assert!(after > unlost / 5.0, "packet {k}: {after:.0} against {unlost:.0}");
    }
}

#[test]
fn a_lost_packet_is_concealed_with_comfort_noise_shaped_by_the_voices_filter() {
    // Comfort noise adds a few units to the concealed samples: no level or
    // shape tells it filtered from not, only the samples. These are this
    // decoder's own, pinned when its filter was fixed to the SDK's SMLAWB
    // (the C decoder's samples of a lost packet are not at hand).
    let pcm = silk::decode(&with_packet_lost(20), 24_000).unwrap();
    let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        "8fb8ad525aa9dfe68604d6fcc99e06fdff977b9e18499bca55282a00eade76e0"
    );
}

#[test]
fn an_unvoiced_frame_after_a_lost_voiced_one_begins_voiced_on_the_last_pitch() {
    // Packet 28 is unvoiced, 26 and 27 voiced: with 27 lost, the first half
    // of 28 is made as voiced, on the pitch 26 ended with, as the SDK
    // conceals; read as the unvoiced frame it is, its samples differ. These
    // are this decoder's own (the C decoder's samples of a lost packet are
    // not at hand).
    let pcm = silk::decode(&with_packet_lost(27), 24_000).unwrap();
    let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        "af7ac0065504dee50718e8563a45e294c8807289c831bbf970e1680f9ec29f2d"
    );
}

#[test]
fn a_packet_too_short_to_read_is_dropped_and_the_voice_carries_on() {
    const FRAME: usize = 480; // 20 ms at 24 kHz, one packet's
    let clean = silk::decode(TONE, 24_000).unwrap();
    for short in [&[0u8][..], &[0xff; 8]] {
        let pcm = silk::decode(&with_packet(20, short), 24_000).unwrap();
        assert_eq!(pcm.len(), clean.len() - FRAME, "{short:?}: its frame is dropped");
        assert_eq!(pcm[..20 * FRAME], clean[..20 * FRAME], "{short:?}: what came before is kept");
    }
}

#[test]
fn a_packet_the_range_coder_reads_past_its_tables_is_dropped_and_the_voice_carries_on() {
    const FRAME: usize = 480; // 20 ms at 24 kHz, one packet's
    let clean = silk::decode(TONE, 24_000).unwrap();
    // Each random packet in place of packet 1, the voice cut after 3: before
    // the fix 89 of them panicked the decoder, the first in its shell coder.
    let mut failed = Vec::new();
    for (seed, packet) in random_packets().take(3000).enumerate() {
        let voice = first_packets(&with_packet(1, &packet), 3);
        match std::panic::catch_unwind(|| silk::decode(&voice, 24_000)) {
            Ok(Ok(pcm)) if pcm[..FRAME] == clean[..FRAME] => {}
            outcome => failed.push((seed, outcome.map_err(|_| "panicked").map(|r| r.err()))),
        }
    }
    assert!(failed.is_empty(), "{} of 3000: {:?}", failed.len(), &failed[..failed.len().min(5)]);
}

#[test]
fn a_corrupt_packet_early_in_a_voice_is_dropped_and_the_voice_carries_on() {
    const FRAME: usize = 480; // 20 ms at 24 kHz, one packet's
    let clean = silk::decode(&first_packets(TONE, 3), 24_000).unwrap();
    // Seed 277's packet reads as one frame, then the range coder fails on
    // the next: that frame is lost, and concealing it while the decoder is
    // fresh (packet 1, not 14 or 20) overflowed comfort noise's filter.
    let packet = random_packets().nth(277).unwrap();
    let pcm = silk::decode(&first_packets(&with_packet(1, &packet), 3), 24_000).unwrap();
    assert_eq!(pcm.len(), clean.len(), "packet 1's lost frame is dropped, the rest kept");
    assert_eq!(pcm[..FRAME], clean[..FRAME], "frame 0 is kept");
}

/// Packets of random bytes, 10 to 99 long, from xorshift64.
fn random_packets() -> impl Iterator<Item = Vec<u8>> {
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    std::iter::repeat_with(move || {
        let len = 10 + (next() % 90) as usize;
        (0..len).map(|_| next() as u8).collect()
    })
}

/// `voice` cut after its first `n` packets.
fn first_packets(voice: &[u8], n: usize) -> Vec<u8> {
    let mut end = b"\x02#!SILK_V3".len();
    for _ in 0..n {
        end += 2 + i16::from_le_bytes([voice[end], voice[end + 1]]) as usize;
    }
    voice[..end].to_vec()
}

#[test]
fn the_frame_after_a_lost_packet_fades_in_from_the_concealed_level() {
    const FRAME: usize = 480; // 20 ms at 24 kHz, one packet's
    let rms =
        |s: &[i16]| (s.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / s.len() as f64).sqrt();
    // Where the voice swells through the loss, the frame concealed in the
    // lost packet's place is quieter than the one after it, which starts at
    // the concealed level, scaled by the square root of the two energies'
    // ratio, and ramps to its own by its end: its first 2 ms are a few
    // hundredths of its last (about a quarter, were it not faded in).
    for k in [30, 46, 47] {
        let pcm = silk::decode(&with_packet_lost(k), 24_000).unwrap();
        let after = &pcm[k * FRAME..(k + 1) * FRAME];
        let (first, last) = (rms(&after[..48]), rms(&after[FRAME - 48..]));
        assert!(first < last / 10.0, "packet {k}: starts at {first:.0}, ends at {last:.0}");
    }
    // The square root the gain starts at, as this decoder works it out in
    // fixed point (a root's fraction read wrong starts it a fifth lower).
    let pcm = silk::decode(&with_packet_lost(48), 24_000).unwrap();
    let first = rms(&pcm[48 * FRAME..48 * FRAME + 48]);
    assert!((45.0..=51.0).contains(&first), "packet 48: starts at {first:.1}");
}

#[test]
fn a_voice_asked_for_at_another_rate_is_resampled_to_it() {
    // tone.silk is coded at 24 kHz: asked for at 16 kHz, its 1.2 s are
    // 19 200 samples, and still a 440 Hz tone (it rises through zero 440
    // times a second, over its last second, give or take the swell's quiet
    // troughs).
    let pcm = silk::decode(TONE, 16_000).unwrap();
    assert_eq!(pcm.len(), 19_200, "1.2 s at 16 kHz");
    let rises = pcm[3_200..].windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
    assert!((437..=443).contains(&rises), "{rises} Hz");
}
