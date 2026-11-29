//! `wxread messages`: reads one chat's messages out of the account's
//! message databases, its senders' names out of its contacts, and prints
//! the page the messages crate makes of them.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::anyhow;
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension as _, params};
use serde_json::{Value, json};
use wxread_answer::Limit;
use wxread_media::Media;
use wxread_messages::{CHAT_FLAG, Chat, Contact, Cursor, Names, Order, Range, Row, Start};
use wxread_schema::CONTACT_DB;

use crate::account::Account;
use crate::media::{self, MEDIA_DB_PATHS};
use crate::world::World;

/// The message databases, as a refusal of missing keys names them.
pub const MESSAGE_DBS: &str = "message/message_<n>.db";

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
    let page = Store::open(&account)?.page(&chat, range, start, limit)?;
    Ok(json!({
        "account": account.id(),
        "chat": crate::contacts::chat(&account, &chat)?,
        "messages": page.messages,
        "next": page.next.map(|n| n.text()),
    }))
}

/// An account's message databases, each read out of its file once, and
/// what names their senders: what reads the messages of one chat, or of
/// many without reading the databases again for each.
pub struct Store<'a> {
    account: &'a Account,
    contacts_db: Connection,
    contacts: BTreeMap<String, Contact>,
    /// Each message database: its name, its path under db_storage, and it.
    dbs: Vec<(String, String, Connection)>,
    /// Every id the message databases' `Name2Id` names.
    senders: Vec<String>,
}

impl<'a> Store<'a> {
    /// The message databases of `account`, and its contacts.
    pub fn open(account: &'a Account) -> anyhow::Result<Store<'a>> {
        let mut dbs = Vec::new();
        for db in wxread_messages::message_dbs(&account.databases()?) {
            let path = wxread_messages::db_path(&db);
            let conn = account.database(&path)?;
            dbs.push((db, path, conn));
        }
        Store::with(account, dbs)
    }

    /// The store of `account` with the message databases `dbs`, each its
    /// name, its path under db_storage and it, opened by the caller: what a
    /// watch, which reads them itself, answers with.
    pub fn with(
        account: &'a Account,
        dbs: Vec<(String, String, Connection)>,
    ) -> anyhow::Result<Store<'a>> {
        let contacts_db = account.database(CONTACT_DB)?;
        let contacts = contacts(&contacts_db)?;
        let mut store =
            Store { account, contacts_db, contacts, dbs: Vec::new(), senders: Vec::new() };
        for (db, path, conn) in dbs {
            store.put(db, path, conn)?;
        }
        Ok(store)
    }

    /// Message database `db` at `path` put in the store: in place of the
    /// one of its name, else beside them.
    pub fn put(&mut self, db: String, path: String, conn: Connection) -> anyhow::Result<()> {
        self.senders.extend(ids(&conn).map_err(sql_of(&path))?);
        self.senders.sort();
        self.senders.dedup();
        match self.dbs.iter_mut().find(|(name, _, _)| *name == db) {
            Some(slot) => *slot = (db, path, conn),
            None => self.dbs.push((db, path, conn)),
        }
        Ok(())
    }

    /// Each message database it holds: its name, its path, and it.
    pub fn dbs(&self) -> impl Iterator<Item = (&str, &str, &Connection)> {
        self.dbs.iter().map(|(db, path, conn)| (db.as_str(), path.as_str(), conn))
    }

    /// The message databases holding messages of `chat`, by their names.
    pub fn holding(&self, chat: &str) -> anyhow::Result<Vec<String>> {
        let table = wxread_schema::messages_table(chat);
        let mut names = Vec::new();
        for (db, path, conn) in &self.dbs {
            let sql = sql_of(path);
            if has_table(conn, &table).map_err(&sql)? {
                names.push(db.clone());
            }
        }
        Ok(names)
    }

    /// The page of chat `chat`'s messages from `start` within `range`, at
    /// most `limit`, as `wxread messages` answers them; [`NoMessages`] when
    /// WeChat on this Mac holds none of its messages.
    pub fn page(
        &self,
        chat: &str,
        range: Range,
        start: Start<'_>,
        limit: Limit,
    ) -> anyhow::Result<wxread_messages::Page> {
        let account = self.account;
        let table = wxread_schema::messages_table(chat);
        let mut rows = Vec::new();
        let mut found = false;
        for (db, path, conn) in &self.dbs {
            let sql = sql_of(path);
            if !has_table(conn, &table).map_err(&sql)? {
                continue;
            }
            found = true;
            rows.extend(read(conn, db, &table, range, start, limit).map_err(&sql)?);
        }
        if !found {
            return Err(NoMessages(wxread_messages::no_such_chat(chat, account.id())).into());
        }
        self.reading(chat, rows, |chat, names, rows, held| {
            wxread_messages::page(chat, names, rows, range, start, limit, held)
        })
    }

    /// Each of `rows`, messages of `chat`, as `wxread messages` answers it.
    pub fn answered(&self, chat: &str, rows: Vec<Row>) -> anyhow::Result<Vec<Value>> {
        self.reading(chat, rows, |chat, names, rows, held| {
            rows.iter().map(|r| wxread_messages::message(chat, names, r, &held)).collect()
        })
    }

    /// What `answer` makes of `rows`, messages of `chat`, given what reads
    /// them: the chat with the account's own id, the names of its senders,
    /// and whether WeChat holds a media message's file and thumbnail.
    fn reading<T>(
        &self,
        chat: &str,
        rows: Vec<Row>,
        answer: impl FnOnce(&Chat, &Names, Vec<Row>, &dyn Fn(&Media, &Row) -> wxread_media::Held) -> T,
    ) -> anyhow::Result<T> {
        let account = self.account;
        let names =
            Names { contacts: self.contacts.clone(), in_group: in_group(&self.contacts_db, chat)? };
        let own = wxread_messages::names::account_id(account.id(), |id| {
            names.contacts.contains_key(id) || self.senders.iter().any(|s| s == id)
        });
        let chat = Chat { id: chat.to_string(), account: own };
        // The media databases are read only when a voice message may be
        // among the rows, to tell whether WeChat holds its sound.
        let voice = |r: &Row| {
            wxread_messages::kinds::split(r.local_type).0 == wxread_messages::kinds::VOICE
        };
        let voices = if rows.iter().any(voice) {
            media::voices(account, Some(&chat.id), None)?.into_iter().map(|(id, _)| id).collect()
        } else {
            BTreeSet::new()
        };
        let (dir, chat_dir) = (account.dir(), wxread_media::chat_dir(&chat.id));
        let held = |m: &Media, r: &Row| media::held(&dir, m, &chat_dir, r.server_id, &voices);
        Ok(answer(&chat, &names, rows, &held))
    }
}

/// The failure of a chat WeChat on this Mac holds no message of, as the
/// line that says so: told apart from the others by whoever only wants a
/// chat's newest message, if it has one.
#[derive(Debug)]
pub struct NoMessages(String);

impl std::fmt::Display for NoMessages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NoMessages {}

/// The chat `--chat` names, or what fixes it.
pub fn chat(given: Option<&str>) -> anyhow::Result<String> {
    given.filter(|c| !c.is_empty()).map(str::to_string).ok_or_else(|| {
        anyhow!(
            "no chat was named: pass {CHAT_FLAG} <id>, a chat's id as `wxread chats` lists it (a wxid, or a group's <n>@chatroom)"
        )
    })
}

/// The page's worth of rows of the chat's table `table` in message
/// database `db` from `start` within `range`: at most one more than
/// `limit`, in the order `start` reads, so the page knows whether another
/// follows.
fn read(
    conn: &Connection,
    db: &str,
    table: &str,
    range: Range,
    start: Start<'_>,
    limit: Limit,
) -> rusqlite::Result<Vec<Row>> {
    let below = start.after().map(|c| c.bound_in(db));
    let (past, way) = match start.order() {
        Order::NewestFirst => ("<", "DESC"),
        Order::OldestFirst => (">", "ASC"),
    };
    let mut query = conn.prepare(&format!(
        "{} WHERE (?1 IS NULL OR IFNULL(m.create_time, 0) >= ?1) AND (?2 IS NULL OR IFNULL(m.create_time, 0) < ?2)
           AND (?3 IS NULL OR (IFNULL(m.create_time, 0), IFNULL(m.sort_seq, 0), m.local_id) {past} (?3, ?4, ?5))
         ORDER BY 5 {way}, 4 {way}, 1 {way} LIMIT ?6",
        select(table)
    ))?;
    let more = i64::try_from(limit.get()).unwrap_or(i64::MAX).saturating_add(1);
    query
        .query_map(
            params![
                range.from,
                range.to,
                below.map(|b| b.0),
                below.map(|b| b.1),
                below.map(|b| b.2),
                more
            ],
            |r| row(db, r),
        )?
        .collect()
}

/// The newest row of chat `chat` in message database `db`, read out of its
/// file now, if it holds one.
pub fn newest(account: &Account, db: &str, chat: &str) -> anyhow::Result<Option<Row>> {
    let path = wxread_messages::db_path(db);
    let conn = account.database(&path)?;
    let table = wxread_schema::messages_table(chat);
    let sql = sql_of(&path);
    if !has_table(&conn, &table).map_err(&sql)? {
        return Ok(None);
    }
    conn.query_row(
        &format!("{} ORDER BY 5 DESC, 4 DESC, 1 DESC LIMIT 1", select(&table)),
        [],
        |r| row(db, r),
    )
    .optional()
    .map_err(&sql)
}

/// The row of the chat's table `table` in message database `db` whose
/// server id is `server_id`, if it has one.
pub fn by_server_id(
    conn: &Connection,
    db: &str,
    table: &str,
    server_id: i64,
) -> rusqlite::Result<Option<Row>> {
    conn.query_row(&format!("{} WHERE m.server_id = ?1 LIMIT 1", select(table)), [server_id], |r| {
        row(db, r)
    })
    .optional()
}

/// What a failure to query database `path` says: that, decrypted, it is
/// not the database WeChat 4.x keeps.
pub(crate) fn sql_of(path: &str) -> impl Fn(rusqlite::Error) -> anyhow::Error + '_ {
    move |e| anyhow!(wxread_account::not_wechats(path, &e.to_string()))
}

/// Whether the message database `conn` has the table `table`: a chat's,
/// when it holds some of its messages.
pub fn has_table(conn: &Connection, table: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [table],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
}

/// The query of a [`Row`] of the chat's table `table`, its sender's id
/// joined from `Name2Id`, before its `WHERE`.
pub(crate) fn select(table: &str) -> String {
    format!(
        "SELECT m.local_id, IFNULL(m.server_id, 0), IFNULL(m.local_type, 0), IFNULL(m.sort_seq, 0), IFNULL(m.create_time, 0), n.user_name, m.message_content, m.WCDB_CT_message_content, m.packed_info_data
         FROM {table} m LEFT JOIN Name2Id n ON n.rowid = m.real_sender_id"
    )
}

/// The [`Row`] of message database `db` that [`select`] read as `r`.
pub(crate) fn row(db: &str, r: &rusqlite::Row) -> rusqlite::Result<Row> {
    Ok(Row {
        db: db.to_string(),
        local_id: r.get(0)?,
        server_id: r.get(1)?,
        local_type: r.get(2)?,
        sort_seq: r.get(3)?,
        create_time: r.get(4)?,
        sender: r.get::<_, Option<String>>(5)?.filter(|s| !s.is_empty()),
        content: bytes(r.get(6)?),
        compressed: r.get(7)?,
        packed: bytes(r.get(8)?),
    })
}

/// A column's value as the bytes it holds.
pub(crate) fn bytes(value: Sql) -> Vec<u8> {
    match value {
        Sql::Text(s) => s.into_bytes(),
        Sql::Blob(b) => b,
        Sql::Integer(n) => n.to_string().into_bytes(),
        Sql::Real(x) => x.to_string().into_bytes(),
        Sql::Null => Vec::new(),
    }
}

/// Every id a message database's `Name2Id` names.
pub(crate) fn ids(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut query = conn.prepare("SELECT user_name FROM Name2Id")?;
    let ids = query.query_map([], |r| r.get::<_, Option<String>>(0))?;
    ids.filter_map(Result::transpose).collect()
}

/// What the account calls each contact, by its id.
pub(crate) fn contacts(db: &Connection) -> anyhow::Result<BTreeMap<String, Contact>> {
    let sql = sql_of(CONTACT_DB);
    let mut query = db.prepare("SELECT username, remark, nick_name FROM contact").map_err(&sql)?;
    let contacts = query
        .query_map([], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                Contact { remark: r.get(1)?, nick_name: r.get(2)? },
            ))
        })
        .and_then(Iterator::collect)
        .map_err(&sql)?;
    Ok(contacts)
}

/// What each member of `chat` calls themselves in it, when it is a group.
pub(crate) fn in_group(db: &Connection, chat: &str) -> anyhow::Result<BTreeMap<String, String>> {
    if wxread_chats::Kind::of(chat) != wxread_chats::Kind::Group {
        return Ok(BTreeMap::new());
    }
    let sql = sql_of(CONTACT_DB);
    let buffer: Option<Vec<u8>> = db
        .query_row("SELECT ext_buffer FROM chat_room WHERE username = ?1", [chat], |r| r.get(0))
        .optional()
        .map_err(&sql)?
        .flatten();
    Ok(buffer
        .map(|b| wxread_contacts::names_in_group(&b).into_iter().collect())
        .unwrap_or_default())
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
        Kind::Recall => "`{text, recalled}`: a message its sender recalled, which WeChat rewrites into this notice in its place; its sender is who recalled it: the account for its own, else the member who goes by the name in quotes the text shows them by (null when none does, or several), in a direct chat the other; recalled the id of the message recalled, when WeChat's notice holds it (most do not: null).".into(),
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
        Kind::File => "`{name, stored_as, size, extension, file_present, thumbnail_present}`: stored_as finds `msg/file/<YYYY-MM>/<stored_as>`; size in bytes.".into(),
        Kind::Sticker => "`{md5, url, file_present, thumbnail_present}`: url its address on WeChat's CDN, md5 that of its bytes.".into(),
        Kind::Voice => format!(
            "`{{length_ms, transcription, file_present, thumbnail_present}}`: transcription the text WeChat heard in it, when the account converted it to text in WeChat (转文字); its sound is in {MEDIA_DB_PATHS}, by the message's id; `wxread voice <id> --chat <chat> --out <path>` writes it as a file that plays."
        ),
        Kind::System => "`{text}`: any other notice of WeChat's.".into(),
        Kind::Unknown => "`{}`: anything else, read from content, type and subtype; a message whose XML does not read is unknown, never an error.".into(),
    }
}
