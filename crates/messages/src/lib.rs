//! What `wxread messages` answers of the rows it read: each message of a
//! chat as its kind, its sender named, newest first or oldest first, a
//! page at a time (where a page starts and ends is `paging`). The effect
//! crate reads the rows out of the account's message databases and the
//! names out of its contacts; nothing here reads or writes.

use std::io::Read as _;

use serde_json::{Map, Value, json};
use wxread_answer::{Limit, rfc3339};
use wxread_media::{Held, Media};

pub mod kinds;
pub mod media;
pub mod names;
pub mod note;
mod paging;
mod proto;

pub use kinds::Kind;
pub use names::{Contact, Names};
pub use paging::{Cursor, Order, Range, Start, oldest_first};

/// The options that pick a chat and a stretch of time.
pub const CHAT_FLAG: &str = "--chat";
pub const FROM_FLAG: &str = "--from";
pub const TO_FLAG: &str = "--to";
/// The option that reads a chat forward, from its first message.
pub const OLDEST_FIRST_FLAG: &str = "--oldest-first";

/// One row of a chat's messages table, as one message database holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The database it is in, by its name: `message_0`, `biz_message_1`.
    pub db: String,
    pub local_id: i64,
    /// WeChat's id of it: 0 for one the server never saw.
    pub server_id: i64,
    pub local_type: i64,
    pub sort_seq: i64,
    /// When it was sent, in seconds since the epoch.
    pub create_time: i64,
    /// Its sender's id, from `real_sender_id` through `Name2Id`.
    pub sender: Option<String>,
    /// `message_content`, as stored.
    pub content: Vec<u8>,
    /// `WCDB_CT_message_content`: [`wxread_schema::ZSTD`] for compressed.
    pub compressed: Option<i64>,
    /// `packed_info_data`.
    pub packed: Vec<u8>,
}

/// One page of a chat's messages.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub messages: Vec<Value>,
    /// Where the next page starts, when there are messages past this one.
    pub next: Option<Cursor>,
}

/// What a chat is, to read its messages: its id, and the account's own id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chat {
    pub id: String,
    pub account: String,
}

impl Chat {
    fn is_group(&self) -> bool {
        wxread_chats::Kind::of(&self.id) == wxread_chats::Kind::Group
    }
}

/// The page of `chat`'s messages in `rows` within `range` that starts at
/// `start` and holds at most `limit`: newest first or oldest first, as
/// `start` reads, by when each was sent and its order in that second, so a
/// cursor names one place and each message is on one page; each named by
/// `names`, and a media message's file and thumbnail held as `held` says.
pub fn page(
    chat: &Chat,
    names: &Names,
    rows: Vec<Row>,
    range: Range,
    start: Start<'_>,
    limit: Limit,
    held: impl Fn(&Media, &Row) -> Held,
) -> Page {
    let (rows, next) = paging::rows(rows, range, start, limit);
    Page { messages: rows.iter().map(|r| message(chat, names, r, &held)).collect(), next }
}

/// `row` as the answer has it: its id, time and sender (one its content
/// names only by name, who goes by it in `names`), its kind and that
/// kind's fields, a media kind's with whether WeChat holds its file and
/// thumbnail as `held` says, and beside them WeChat's content and type.
pub fn message(
    chat: &Chat,
    names: &Names,
    row: &Row,
    held: &impl Fn(&Media, &Row) -> Held,
) -> Value {
    let Read { sender, content, mut parsed } = read(chat, row);
    let sender = sender.or_else(|| parsed.named.as_deref().and_then(|n| names.who(chat, n)));
    if parsed.kind == Kind::Note
        && let Some(fields) = note::read(chat, row, &|m: &Media| Some(held(m, row)))
    {
        parsed.fields = fields;
    }
    if let Some(found) = media::locate(parsed.kind, &parsed.fields) {
        let h = held(&found, row);
        parsed.fields.insert("file_present".into(), json!(h.file));
        parsed.fields.insert("thumbnail_present".into(), json!(h.thumbnail));
    }
    if parsed.kind == Kind::GroupNotice {
        posted(&mut parsed.fields, sender.as_deref(), row.create_time);
    }
    shown(parsed.kind, &mut parsed.fields, names);
    let (t, sub) = kinds::split(row.local_type);
    let mut out = Map::new();
    out.insert("id".into(), json!((row.server_id != 0).then(|| row.server_id.to_string())));
    out.insert("at".into(), json!(rfc3339(row.create_time)));
    out.insert("sender".into(), names.person(sender.as_deref(), None));
    out.insert("kind".into(), json!(parsed.kind.name()));
    out.insert(parsed.kind.name().into(), Value::Object(parsed.fields));
    out.insert("type".into(), json!(t));
    out.insert("subtype".into(), json!(sub));
    out.insert("content".into(), json!(content));
    Value::Object(out)
}

/// A group notice's `fields`, posted by whom and when its XML says, else
/// by `sender` at `sent`.
fn posted(fields: &mut Map<String, Value>, sender: Option<&str>, sent: i64) {
    if fields.get("by").is_none_or(Value::is_null) {
        fields.insert("by".into(), names::person(sender, None));
    }
    if fields.get("at").is_none_or(Value::is_null) {
        fields.insert("at".into(), json!(rfc3339(sent)));
    }
}

/// Every person the `fields` of a message of `kind` name, shown as
/// `names` shows them, else by the name the message gives them.
fn shown(kind: Kind, fields: &mut Map<String, Value>, names: &Names) {
    let (alone, listed) = kind.persons();
    if kind == Kind::Note
        && let Some(items) = fields.get_mut("items").and_then(Value::as_array_mut)
    {
        wxread_favorites::name_senders(items, &|id, given| names.person(id, given));
    }
    let mut all = Value::Object(std::mem::take(fields));
    for at in alone {
        if let Some(found) = all.pointer_mut(at) {
            names.name(found);
        }
    }
    if let Some((list, at)) = listed {
        for item in all.pointer_mut(list).and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(found) = item.pointer_mut(at) {
                names.name(found);
            }
        }
    }
    if let Value::Object(map) = all {
        *fields = map;
    }
}

/// A row of a chat, read: who said it, its content as the answer has it,
/// and its kind.
pub struct Read {
    pub sender: Option<String>,
    pub content: String,
    pub parsed: kinds::Parsed,
}

/// `row` of `chat`, read: its sender, its content decompressed and without
/// a group's `<sender>:\n`, and its kind with that kind's fields.
pub fn read(chat: &Chat, row: &Row) -> Read {
    let (sender, content) = said(chat, row);
    let mut parsed = kinds::parse(&chat.account, row.local_type, &content, &row.packed);
    let sender = parsed.sender.take().or(sender);
    Read { sender, content, parsed }
}

/// How many of a group's newest messages [`recent`] reads.
pub const RECENT: usize = 50;

/// Who sent most of a group's newest messages: what tells a group only
/// one sender posts into (ads) from one people talk in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recent {
    /// How many of its [`RECENT`] newest messages name their sender: a
    /// system message names none.
    pub messages: usize,
    /// Who sent the most of those: of two who sent as many, the one who
    /// sent the newer.
    pub top_sender: String,
    /// How many of those they sent.
    pub from_top_sender: usize,
}

/// Of `rows`, `chat`'s messages newest first, the [`RECENT`] newest, as
/// [`Recent`] counts them; None when none of them names its sender.
pub fn recent(chat: &Chat, rows: &[Row]) -> Option<Recent> {
    let mut counted: Vec<(String, usize)> = Vec::new();
    let mut messages: usize = 0;
    for row in rows.iter().take(RECENT) {
        let Some(sender) = read(chat, row).sender else { continue };
        messages = messages.saturating_add(1);
        match counted.iter_mut().find(|(s, _)| *s == sender) {
            Some((_, n)) => *n = n.saturating_add(1),
            None => counted.push((sender, 1)),
        }
    }
    // `counted` is in the order each first sent, newest first: of two who
    // sent as many, the first found is kept.
    let mut top: Option<(String, usize)> = None;
    for (sender, n) in counted {
        if top.as_ref().is_none_or(|(_, most)| n > *most) {
            top = Some((sender, n));
        }
    }
    top.map(|(top_sender, from_top_sender)| Recent { messages, top_sender, from_top_sender })
}

/// What finds the file of `row`, a message of `chat`; or, for one that
/// carries none, its kind.
pub fn media_of(chat: &Chat, row: &Row) -> Result<Media, Kind> {
    let parsed = read(chat, row).parsed;
    media::locate(parsed.kind, &parsed.fields).ok_or(parsed.kind)
}

/// Who said `row` in `chat`, and what: its content decompressed, a
/// group's without the `<sender>:\n` WeChat starts it with, its sender
/// from that prefix when the row names none.
fn said(chat: &Chat, row: &Row) -> (Option<String>, String) {
    let content = text_of(row);
    if !chat.is_group() {
        return (row.sender.clone(), content);
    }
    match (&row.sender, content.split_once(":\n")) {
        (Some(s), Some((prefix, rest))) if prefix == s => (Some(s.clone()), rest.to_string()),
        (None, Some((prefix, rest)))
            if !prefix.is_empty()
                && !prefix.contains(char::is_whitespace)
                && !prefix.contains('<') =>
        {
            (Some(prefix.to_string()), rest.to_string())
        }
        _ => (row.sender.clone(), content),
    }
}

/// A row's content as text: [`content_text`] of it.
fn text_of(row: &Row) -> String {
    content_text(&row.content, row.compressed)
}

/// `content`, a message's `message_content` as stored, as text:
/// zstd-decompressed when `compressed` (its `WCDB_CT_message_content`) says
/// it is, bytes that are not UTF-8 replaced.
pub fn content_text(content: &[u8], compressed: Option<i64>) -> String {
    let unzstd = |bytes: &[u8]| {
        let mut out = Vec::new();
        ruzstd::decoding::StreamingDecoder::new(bytes).ok()?.read_to_end(&mut out).ok()?;
        Some(out)
    };
    let bytes = match compressed {
        Some(wxread_schema::ZSTD) => unzstd(content).unwrap_or_else(|| content.to_vec()),
        _ => content.to_vec(),
    };
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The message databases `databases` (each a path under `db_storage`)
/// holds, by name (`message_0`), in order: those of people and groups,
/// then those of official accounts, each by its number.
pub fn message_dbs(databases: &[String]) -> Vec<String> {
    let mut found: Vec<(usize, u32, String)> = databases
        .iter()
        .filter_map(|path| {
            wxread_schema::MESSAGE_DBS.iter().enumerate().find_map(|(at, prefix)| {
                let n = path.strip_prefix(prefix)?.strip_suffix(".db")?;
                if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                let name = path.strip_prefix("message/")?.strip_suffix(".db")?;
                Some((at, n.parse().ok()?, name.to_string()))
            })
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, _, name)| name).collect()
}

/// The path under `db_storage` of the message database named `name`.
pub fn db_path(name: &str) -> String {
    format!("message/{name}.db")
}

/// What fixes a chat none of the account's message databases has: one of
/// WeChat's folders is refused naming what reads it; any other is no chat
/// of the account's, or one WeChat on this Mac holds no message of.
pub fn no_such_chat(chat: &str, account: &str) -> String {
    if let Some(folder) = wxread_chats::Folder::of(chat) {
        return folder.not_a_chat();
    }
    format!(
        "account {account} has no messages of chat {chat}: it is no chat of the account's, or WeChat on this Mac holds none of its messages (they were never synced to this Mac, or were deleted); `wxread chats` lists the chats, and `wxread chats --query {chat}` answers whether it is one"
    )
}

#[cfg(test)]
mod tests;
