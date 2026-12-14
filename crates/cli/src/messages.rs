//! `wxread messages`: reads one chat's messages out of the account's
//! message databases, its senders' names out of its contacts, and prints
//! the page the messages crate makes of them.

use anyhow::anyhow;
use serde_json::{Value, json};
use wxread_answer::Limit;
use wxread_messages::{CHAT_FLAG, Cursor, Order, Range, Start};
use wxread_schema::CONTACT_DB;

use crate::account::Account;
use crate::contacts::Contacts;
use crate::media::MEDIA_DB_PATHS;
use crate::store::{MESSAGE_DBS, Store};
use crate::world::World;

/// What `--account`, `--chat`, `--from`, `--to`, `--limit`, `--cursor`
/// and `--oldest-first` said.
pub struct Asked {
    pub account: Option<String>,
    pub chat: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub limit: Option<String>,
    pub cursor: Option<String>,
    pub oldest_first: bool,
}

/// What messages answers of `world`.
pub fn run(world: &World, asked: &Asked) -> anyhow::Result<Value> {
    let chat = chat(asked.chat.as_deref())?;
    let limit = Limit::parse(asked.limit.as_deref(), "messages").map_err(|e| anyhow!(e))?;
    let range = Range::parse(asked.from.as_deref(), asked.to.as_deref()).map_err(|e| anyhow!(e))?;
    let order = Order::of(asked.oldest_first);
    let cursor = asked
        .cursor
        .as_deref()
        .map(|c| Cursor::parse(c, order))
        .transpose()
        .map_err(|e| anyhow!(e))?;
    let start = cursor.as_ref().map_or(Start::First(order), Start::After);
    let account =
        Account::open(world, asked.account.as_deref(), &[CONTACT_DB, MESSAGE_DBS, MEDIA_DB_PATHS])?;
    let contact_db = account.database(CONTACT_DB)?;
    let store = Store::open(&account, &contact_db)?;
    let page = store.page(&chat, range, start, limit)?;
    let shown = Contacts::read(account.id(), &contact_db)?.display_names();
    Ok(json!({
        "account": account.id(),
        "own_id": store.own(),
        "chat": crate::contacts::named(&shown, &chat),
        "messages": page.messages,
        "next": page.next.map(|n| n.text()),
    }))
}

/// The chat `--chat` names, or what fixes it.
pub fn chat(given: Option<&str>) -> anyhow::Result<String> {
    given.filter(|c| !c.is_empty()).map(str::to_string).ok_or_else(|| {
        anyhow!(
            "no chat was named: pass {CHAT_FLAG} <id>, a chat's id as `wxread chats` lists it (a wxid, or a group's <n>@chatroom)"
        )
    })
}

/// What the help says of a message of `kind`: its object's fields, and what
/// each holds. Every kind has its line: a kind added without one does not
/// compile.
pub(crate) fn kind_help(kind: wxread_messages::Kind) -> String {
    use wxread_messages::Kind;
    match kind {
        Kind::Text => "`{text}`".into(),
        Kind::Link => "`{to, title, summary, url, source}`: to is \"web_page\", \"music\", \"video\", \"mini_program\", \"channels_feed\" or \"channels_live\"; source the site, account or mini-program. For a channels feed or live, title is its description (its author's nickname when it has none) and summary its author's nickname: WeChat's own title and description of it are a placeholder for clients too old to show it.".into(),
        Kind::Quote => "`{text, quoted: {id, sender, excerpt}}`: the reply, and the quoted message's id, sender and, for a text, its words.".into(),
        Kind::Location => "`{latitude, longitude, name, address}`".into(),
        Kind::Card => "`{contact}`: the contact the card shares.".into(),
        Kind::Forward => "`{title, messages: [{sender, at, kind, content, type, inside}]}`: each message forwarded, in order; one forwarded inside another follows it, its inside the position in this list of the forward it sits in (null at the top).".into(),
        Kind::Note => format!(
            "`{{items: [{{kind, <kind>, sender, at, type}}]}}`: a note (笔记) sent into the chat, read as `wxread favorites` reads a favorite's note: each part of it, in order, as its kind with that kind's fields: its paragraphs (text `{{text}}`), places (location `{{latitude, longitude, name, address}}`), images (image `{{file_id, size, file_present, thumbnail_present}}`), files (file `{{file_id, size, name, extension, file_present, thumbnail_present}}`), links and the rest; type WeChat's number for the part ({}). Its body as WeChat renders it is a file of extension htm, its first part. file_id is what `wxread file get <file_id> --out <path>` writes ({}<message>:<item>), size its bytes; a note's video or voice message has file_id and file_present null: where WeChat keeps it is not known. sender (`{{id, display_name}}`) and at are null when the note keeps none, as a note written by the account does.",
            crate::favorites::numbered(&wxread_favorites::DATATYPES),
            wxread_messages::note::FILE_PREFIX
        ),
        Kind::Solitaire => "`{id, title, example, starter: {id, display_name}, entries: [{number, member: {id, display_name}, text, at}], text}`: a 接龙 (a sign-up list in a group), as this message shows it, each who adds or changes an entry sending it again; id WeChat's solitaire id, the same in every message of one 接龙, so the newest of them is its list now (null when WeChat's record holds none, as some do); title what it is for, without WeChat's \"#接龙\"; example the line it gives entries to follow; starter who started it; entries in order: number its place (1 first), member who added it, text what it says, at when it was added (RFC 3339, UTC); each person by id and shown as the sender is; text all it shows, as WeChat shows it.".into(),
        Kind::Recall => "`{text, recalled}`: a message its sender recalled, which WeChat rewrites into this notice in its place; its sender is who recalled it: the account for its own, else the member who goes by the name in quotes the text shows them by (null when none does, or several), in a direct chat the other; recalled the id of the message recalled, when WeChat's notice holds it (most do not: null). The message recalled is no longer read anywhere: WeChat rewrote it into this notice, so what it said, its kind and its file are gone, and no field, command or file gives them.".into(),
        Kind::Nudge => "`{from, to, text}`: who nudged whom.".into(),
        Kind::Join => "`{contacts, by, text}`: who joined the group (a list), and who brought them in.".into(),
        Kind::Leave => "`{contacts, by, text}`: who left or was removed (a list), and by whom.".into(),
        Kind::Renamed => "`{name, by, text}`: the group's new name, and who gave it.".into(),
        Kind::Transfer => "`{amount_fen, state, memo}`: the amount in fen (1/100 yuan) when shown, state \"sent\", \"received\" or \"returned\".".into(),
        Kind::RedPacket => "`{amount_fen, state, memo}`: WeChat shows no amount.".into(),
        Kind::Call => "`{medium, state, seconds, text}`: a voice or video call, medium \"voice\" or \"video\"; state \"connected\", \"cancelled\" (by the one who called), \"declined\" (by the one called) or \"missed\" (not answered), null when its text says none of these (answered on another device); seconds how long a connected one lasted (通话时长 01:04:50 is 3890), null for the rest; text what WeChat shows of it.".into(),
        Kind::GroupNotice => "`{text, by, at}`: the group's notice (群公告) posted into its chat: its text; who posted it; when it was posted (RFC 3339, UTC). `wxread group <id>` answers the notice it has now.".into(),
        Kind::Image => "`{name, md5, file_present, thumbnail_present}`: name finds its file, `msg/attach/<md5 of the chat id>/<YYYY-MM>/Img/<name>.dat` under the account's directory, sealed.".into(),
        Kind::Video => "`{name, seconds, md5, file_present, thumbnail_present}`: name finds `msg/video/<YYYY-MM>/<name>.mp4` and `<name>_thumb.jpg`.".into(),
        Kind::File => "`{name, stored_as, size, extension, md5, file_present, thumbnail_present}`: stored_as finds `msg/file/<YYYY-MM>/<stored_as>`, else the copy WeChat renamed `<stem>(<n>)<.ext>` when it downloaded it beside one of its name, of its size and md5; size in bytes, md5 that of its bytes.".into(),
        Kind::Sticker => "`{md5, url, file_present, thumbnail_present}`: url its address on WeChat's CDN, md5 that of its bytes.".into(),
        Kind::Voice => format!(
            "`{{length_ms, transcription, file_present, thumbnail_present}}`: transcription the text WeChat heard in it, when the account converted it to text in WeChat (转文字); its sound is in {MEDIA_DB_PATHS}, by the message's id; `wxread voice <id> --chat <chat> --out <path>` writes it as a file that plays."
        ),
        Kind::System => "`{text}`: any other notice of WeChat's.".into(),
        Kind::Unknown => "`{}`: anything else, read from content, type and subtype; a message whose XML does not read is unknown, never an error.".into(),
    }
}
