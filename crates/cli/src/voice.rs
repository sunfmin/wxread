//! `wxread voice`: finds one voice message in its chat's message
//! databases, its sound in the account's media databases, decodes the
//! SILK or Opus in-process (docs/adr/0007-voice-is-decoded-in-process.md)
//! and writes the file `--out` names: the one file wxread writes.

use std::path::PathBuf;

use anyhow::anyhow;
use serde_json::{Value, json};
use wxread_media::Held;
use wxread_messages::{Chat, Names};
use wxread_schema::CONTACT_DB;
use wxread_voice::SAMPLE_RATE;

use crate::account::Account;
use crate::media::{self, MEDIA_DB_PATHS};
use crate::messages;
use crate::store::{MESSAGE_DBS, MessageDb};
use crate::world::World;

/// What the message id, `--account`, `--chat`, `--out` and `--raw` said.
pub struct Asked {
    pub id: String,
    pub account: Option<String>,
    pub chat: Option<String>,
    pub out: Option<PathBuf>,
    pub raw: bool,
}

/// What voice answers of `world`, once it has written the file.
pub fn run(world: &World, asked: &Asked) -> anyhow::Result<Value> {
    let chat = messages::chat(asked.chat.as_deref())?;
    let id = wxread_voice::message_id(&asked.id).map_err(|e| anyhow!(e))?;
    let out = asked.out.clone().ok_or_else(|| anyhow!(wxread_voice::no_out()))?;
    let account =
        Account::open(world, asked.account.as_deref(), &[CONTACT_DB, MESSAGE_DBS, MEDIA_DB_PATHS])?;
    let mut found = false;
    let mut row = None;
    for db in MessageDb::all(&account)? {
        let db = db?;
        found = found || db.holds(&chat);
        row = db.by_server_id(&chat, id)?;
        if row.is_some() {
            break;
        }
    }
    if !found {
        return Err(anyhow!(wxread_messages::no_such_chat(&chat, account.id())));
    }
    let row = row.ok_or_else(|| anyhow!(wxread_voice::no_such_message(id, &chat, account.id())))?;
    let said = Chat { id: chat.clone(), account: account.id().to_string() };
    // Voice answers none of what WeChat holds: the sound it writes is read below.
    let message =
        wxread_messages::message(&said, &Names::default(), &row, &|_: &_, _: &_| Held::default());
    let kind = message["kind"].as_str().unwrap_or_default();
    if kind != "voice" {
        return Err(anyhow!(wxread_voice::not_a_voice(id, &chat, kind)));
    }
    let sound = media::voices(&account, Some(&chat), Some(id))?
        .into_iter()
        .next()
        .map(|(_, sound)| sound)
        .ok_or_else(|| anyhow!(wxread_voice::no_sound(id, &chat, account.id())))?;
    let pcm = decode(&sound);
    let (format, bytes) = if asked.raw {
        (wxread_voice::raw_format(&sound), sound)
    } else {
        let undecodable = |why: &str| anyhow!(wxread_voice::undecodable(id, &chat, &sound, why));
        let pcm = pcm.as_ref().map_err(|why| undecodable(why))?;
        let wav = wxread_voice::wav(pcm, SAMPLE_RATE)
            .ok_or_else(|| undecodable("longer than a WAV holds"))?;
        (Some(wxread_voice::WAV), wav)
    };
    let path = std::path::absolute(&out).unwrap_or(out);
    let shown = path.display().to_string();
    std::fs::write(&path, &bytes)
        .map_err(|e| anyhow!(wxread_voice::unwritable(&shown, &e.to_string())))?;
    Ok(json!({
        "account": account.id(),
        "chat": crate::contacts::chat(&account, &chat)?,
        "id": id.to_string(),
        "path": shown,
        "format": format,
        "duration_ms": pcm.ok().and_then(|pcm| wxread_voice::duration_ms(pcm.len(), SAMPLE_RATE)),
        "size": bytes.len(),
        "length_ms": message["voice"]["length_ms"],
        "transcription": message["voice"]["transcription"],
    }))
}

/// The samples `sound` decodes to at [`SAMPLE_RATE`], or why it does not
/// decode: a decoder that panics on bytes it was not written for is a
/// failure to decode, not the end of the run.
fn decode(sound: &[u8]) -> Result<Vec<i16>, String> {
    let quiet = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let decoded = std::panic::catch_unwind(|| match wxread_voice::opus_packets(sound) {
        Some(packets) => opus(&packets),
        None => silk::decode(sound, SAMPLE_RATE).map_err(|e| e.to_string()),
    });
    std::panic::set_hook(quiet);
    match decoded {
        Ok(decoded) => decoded,
        Err(_) => Err("the decoder failed on it".to_string()),
    }
}

/// The samples Opus `packets` decode to at [`SAMPLE_RATE`], mono; a lost one
/// (empty) is concealed for the 20 ms WeChat's packets last.
fn opus(packets: &[&[u8]]) -> Result<Vec<i16>, String> {
    const LOST: usize = SAMPLE_RATE as usize / 50;
    // The longest an Opus packet lasts: 120 ms.
    let mut frame = [0; LOST * 6];
    if packets.is_empty() {
        return Err("it holds no packet".to_string());
    }
    let mut decoder =
        opus_pure::OpusDecoder::new(SAMPLE_RATE as i32, 1).map_err(|e| e.to_string())?;
    let mut pcm = Vec::new();
    for packet in packets {
        let most = if packet.is_empty() { LOST } else { frame.len() };
        let n = decoder.decode_s16(packet, most, &mut frame).map_err(|e| e.to_string())?;
        pcm.extend_from_slice(&frame[..n]);
    }
    Ok(pcm)
}
