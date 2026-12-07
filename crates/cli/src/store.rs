//! An account's message databases and the names of those who speak in
//! them: what every command that reads messages reads them through. The
//! tables and the SQL that reads them stay in here; a caller names a chat
//! and is answered its rows.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension as _, Params, params};
use serde_json::Value;
use wxread_answer::Limit;
use wxread_media::Media;
use wxread_messages::{Chat, Contact, Names, Order, Range, Row, Start};
use wxread_schema::{CONTACT_DB, messages_table};

use crate::account::{Account, bytes, sql_of};
use crate::media;

/// The message databases, as a refusal of missing keys names them.
pub const MESSAGE_DBS: &str = "message/message_<n>.db";

/// One message database, open, as it was when it was read. A chat it holds
/// no message of has no rows in it, which is no failure.
pub struct MessageDb {
    name: String,
    path: String,
    conn: Connection,
    /// Every id its `Name2Id` names.
    ids: BTreeSet<String>,
    /// Every table it has.
    tables: BTreeSet<String>,
}

/// Which of a chat's rows are read, and which way: all of them, newest
/// first, unless it says.
#[derive(Debug, Clone, Copy, Default)]
pub struct Part {
    pub range: Range,
    pub order: Order,
    /// Only those that come, in `order`, after this `(create_time,
    /// sort_seq, local_id)`.
    pub after: Option<(i64, i64, i64)>,
    /// None of those whose `local_id` is from the first to the last.
    pub without: Option<(i64, i64)>,
}

/// A message found by its server id alone: its row, its chat, and the
/// directory its chat's images are kept under.
pub struct Found {
    pub row: Row,
    pub chat: String,
    pub chat_dir: String,
}

impl MessageDb {
    /// Message database `name` (`message_0`) of `account`, read out of its
    /// file now.
    pub fn open(account: &Account, name: &str) -> anyhow::Result<MessageDb> {
        MessageDb::of(name, account.database(&wxread_messages::db_path(name))?)
    }

    /// Every message database of `account`, each read only when it is
    /// reached.
    pub fn all(
        account: &Account,
    ) -> anyhow::Result<impl Iterator<Item = anyhow::Result<MessageDb>> + '_> {
        let names = wxread_messages::message_dbs(&account.databases()?);
        Ok(names.into_iter().map(|name| MessageDb::open(account, &name)))
    }

    /// Message database `name`, opened by the caller as `conn`.
    pub fn of(name: &str, conn: Connection) -> anyhow::Result<MessageDb> {
        let path = wxread_messages::db_path(name);
        let column = |sql: &str| -> anyhow::Result<BTreeSet<String>> {
            conn.prepare(sql)
                .and_then(|mut q| q.query_map([], |r| r.get(0))?.collect())
                .map_err(sql_of(&path))
        };
        let ids = column("SELECT user_name FROM Name2Id WHERE user_name IS NOT NULL")?;
        let tables = column("SELECT name FROM sqlite_master WHERE type = 'table'")?;
        Ok(MessageDb { name: name.to_string(), path, conn, ids, tables })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether it holds a table of `chat`'s messages.
    pub fn holds(&self, chat: &str) -> bool {
        self.tables.contains(&messages_table(chat))
    }

    /// The chats it holds, by id. A chat's table is named by a hash of its
    /// id, so a chat is known only by an id `Name2Id` or `also` gives.
    pub fn chats<'a>(&'a self, also: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
        let known = self.ids.iter().map(String::as_str).chain(also);
        known.filter(|id| self.holds(id)).map(String::from).collect()
    }

    /// The first `most` rows of `part` of `chat`.
    pub fn rows(&self, chat: &str, part: &Part, most: usize) -> anyhow::Result<Vec<Row>> {
        self.part(chat, part, i64::try_from(most).unwrap_or(i64::MAX), most, Some)
    }

    /// What `find` makes of the rows of `part` of `chat`, read until it
    /// has made `most`.
    pub fn find<T>(
        &self,
        chat: &str,
        part: &Part,
        most: usize,
        find: impl FnMut(Row) -> Option<T>,
    ) -> anyhow::Result<Vec<T>> {
        // To SQLite, a negative LIMIT is none.
        self.part(chat, part, -1, most, find)
    }

    fn part<T>(
        &self,
        chat: &str,
        part: &Part,
        limit: i64,
        most: usize,
        find: impl FnMut(Row) -> Option<T>,
    ) -> anyhow::Result<Vec<T>> {
        let (past, way) = match part.order {
            Order::NewestFirst => ("<", "DESC"),
            Order::OldestFirst => (">", "ASC"),
        };
        let wanted = format!(
            "WHERE (?1 IS NULL OR IFNULL(m.create_time, 0) >= ?1) AND (?2 IS NULL OR IFNULL(m.create_time, 0) < ?2)
               AND (?3 IS NULL OR (IFNULL(m.create_time, 0), IFNULL(m.sort_seq, 0), m.local_id) {past} (?3, ?4, ?5))
               AND (?6 IS NULL OR m.local_id < ?6 OR m.local_id > ?7)
             ORDER BY 5 {way}, 4 {way}, 1 {way} LIMIT ?8"
        );
        let (after, without) = (part.after, part.without);
        let given = params![
            part.range.from,
            part.range.to,
            after.map(|a| a.0),
            after.map(|a| a.1),
            after.map(|a| a.2),
            without.map(|w| w.0),
            without.map(|w| w.1),
            limit,
        ];
        self.select(&messages_table(chat), &wanted, given, most, find)
    }

    /// The rows of `chat` above `mark` (all, for None), sent at or after
    /// `from` when given, in no order.
    pub fn above(
        &self,
        chat: &str,
        mark: Option<i64>,
        from: Option<i64>,
    ) -> anyhow::Result<Vec<Row>> {
        let wanted = "WHERE (?1 IS NULL OR m.local_id > ?1) AND (?2 IS NULL OR IFNULL(m.create_time, 0) >= ?2)";
        self.select(&messages_table(chat), wanted, params![mark, from], usize::MAX, Some)
    }

    /// The message of `chat` whose row is `local_id`.
    pub fn by_local_id(&self, chat: &str, local_id: i64) -> anyhow::Result<Option<Row>> {
        self.one(&messages_table(chat), "WHERE m.local_id = ?1", local_id)
    }

    /// The message of `chat` whose server id is `server_id`.
    pub fn by_server_id(&self, chat: &str, server_id: i64) -> anyhow::Result<Option<Row>> {
        self.one(&messages_table(chat), BY_SERVER_ID, server_id)
    }

    /// The message whose server id is `server_id`, of whichever chat holds
    /// it: one whose id `Name2Id` does not name is called by its hash.
    pub fn anywhere(&self, server_id: i64) -> anyhow::Result<Option<Found>> {
        for table in &self.tables {
            let Some(chat_dir) = table
                .strip_prefix("Msg_")
                .filter(|h| h.len() == 32 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            else {
                continue;
            };
            if let Some(row) = self.one(table, BY_SERVER_ID, server_id)? {
                let chat = self.ids.iter().find(|id| messages_table(id) == *table);
                let chat = chat.map_or(chat_dir, String::as_str).to_string();
                return Ok(Some(Found { row, chat, chat_dir: chat_dir.to_string() }));
            }
        }
        Ok(None)
    }

    /// The highest `local_id` of `chat`'s rows and when its newest message
    /// was sent; None when it has none.
    pub fn last(&self, chat: &str) -> anyhow::Result<Option<(i64, i64)>> {
        let sql =
            "SELECT MAX(local_id), MAX(IFNULL(create_time, 0)) FROM {table} HAVING COUNT(*) > 0";
        self.ask(&messages_table(chat), sql, [], |r| Ok((r.get(0)?, r.get(1)?)))
    }

    /// Whether `sender` sent any message of `chat`.
    pub fn sent_by(&self, chat: &str, sender: &str) -> anyhow::Result<bool> {
        let sql = "SELECT 1 FROM {table} m JOIN Name2Id n ON n.rowid = m.real_sender_id WHERE n.user_name = ?1 LIMIT 1";
        Ok(self.ask(&messages_table(chat), sql, [sender], |_| Ok(()))?.is_some())
    }

    /// When WeChat made it, which its full-text index names it by; None
    /// when it does not say.
    pub fn stamp(&self) -> anyhow::Result<Option<i64>> {
        Ok(self.ask("TimeStamp", "SELECT timestamp FROM {table}", [], |r| r.get(0))?.flatten())
    }

    fn one(&self, table: &str, wanted: &str, id: i64) -> anyhow::Result<Option<Row>> {
        Ok(self.select(table, wanted, [id], 1, Some)?.pop())
    }

    /// The first row `sql` answers of `{table}`, `table`; None when there
    /// is none, or no such table.
    fn ask<T>(
        &self,
        table: &str,
        sql: &str,
        given: impl Params,
        read: impl FnOnce(&rusqlite::Row) -> rusqlite::Result<T>,
    ) -> anyhow::Result<Option<T>> {
        if !self.tables.contains(table) {
            return Ok(None);
        }
        self.conn
            .query_row(&sql.replace("{table}", table), given, read)
            .optional()
            .map_err(sql_of(&self.path))
    }

    /// What `find` makes of the rows `wanted` (its `WHERE` and what
    /// follows, `m` the message) names of chat's table `table`, read until
    /// it has made `most`: the one place a [`Row`] is read.
    fn select<T>(
        &self,
        table: &str,
        wanted: &str,
        given: impl Params,
        most: usize,
        find: impl FnMut(Row) -> Option<T>,
    ) -> anyhow::Result<Vec<T>> {
        if !self.tables.contains(table) {
            return Ok(Vec::new());
        }
        let read = || -> rusqlite::Result<Vec<T>> {
            let mut query = self.conn.prepare(&format!(
                "SELECT m.local_id, IFNULL(m.server_id, 0), IFNULL(m.local_type, 0), IFNULL(m.sort_seq, 0), IFNULL(m.create_time, 0), n.user_name, m.message_content, m.WCDB_CT_message_content, m.packed_info_data
                 FROM {table} m LEFT JOIN Name2Id n ON n.rowid = m.real_sender_id {wanted}"
            ))?;
            let rows = query.query_map(given, |r| {
                Ok(Row {
                    db: self.name.clone(),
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
            })?;
            let mut find = find;
            rows.filter_map(|row| row.map(&mut find).transpose()).take(most).collect()
        };
        read().map_err(sql_of(&self.path))
    }
}

/// What names the message of a server id.
const BY_SERVER_ID: &str = "WHERE m.server_id = ?1 LIMIT 1";

/// An account's message databases, each read out of its file once, and
/// what names their senders: what reads the messages of one chat, or of
/// many without reading the databases again for each.
pub struct Store<'a> {
    account: &'a Account,
    contact_db: &'a Connection,
    contacts: BTreeMap<String, Contact>,
    dbs: Vec<MessageDb>,
}

impl<'a> Store<'a> {
    /// Every message database of `account`, whose contact database is
    /// `contact_db`.
    pub fn open(account: &'a Account, contact_db: &'a Connection) -> anyhow::Result<Store<'a>> {
        let mut store = Store::empty(account, contact_db)?;
        store.dbs = MessageDb::all(account)?.collect::<Result<_, _>>()?;
        Ok(store)
    }

    /// The store of `account` before any message database is [`put`] in
    /// it: what a watch, which reads them itself, starts with.
    ///
    /// [`put`]: Store::put
    pub fn empty(account: &'a Account, contact_db: &'a Connection) -> anyhow::Result<Store<'a>> {
        Ok(Store { account, contact_db, contacts: contacts(contact_db)?, dbs: Vec::new() })
    }

    /// `db` put in the store: in place of the one of its name, else beside
    /// them.
    pub fn put(&mut self, db: MessageDb) {
        match self.dbs.iter_mut().find(|held| held.name == db.name) {
            Some(slot) => *slot = db,
            None => self.dbs.push(db),
        }
    }

    /// Each message database it holds.
    pub fn dbs(&self) -> &[MessageDb] {
        &self.dbs
    }

    /// The message databases holding messages of `chat`, by their names.
    pub fn holding(&self, chat: &str) -> Vec<String> {
        self.dbs.iter().filter(|db| db.holds(chat)).map(|db| db.name.clone()).collect()
    }

    /// The id of every contact the account knows.
    pub fn contacts(&self) -> impl Iterator<Item = &str> {
        self.contacts.keys().map(String::as_str)
    }

    /// The account's own id, as its contacts or a message database know it.
    pub fn own(&self) -> String {
        wxread_messages::names::account_id(self.account.id(), |id| {
            self.contacts.contains_key(id) || self.dbs.iter().any(|db| db.ids.contains(id))
        })
    }

    /// The names the senders of `chat` are shown by.
    pub fn names(&self, chat: &str) -> anyhow::Result<Names> {
        Ok(Names { contacts: self.contacts.clone(), in_group: in_group(self.contact_db, chat)? })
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
        if !self.dbs.iter().any(|db| db.holds(chat)) {
            let why = wxread_messages::no_such_chat(chat, self.account.id());
            return Err(NoMessages(why).into());
        }
        let mut rows = Vec::new();
        for db in &self.dbs {
            let after = start.after().map(|c| c.bound_in(&db.name));
            let part = Part { range, order: start.order(), after, without: None };
            // One more than the page holds, so it knows whether another follows.
            rows.extend(db.rows(chat, &part, limit.get() + 1)?);
        }
        self.reading(chat, rows.iter().any(voice), |chat, names, held| {
            wxread_messages::page(chat, names, rows, range, start, limit, held)
        })
    }

    /// `row`, a message of `chat`, as `wxread messages` answers it.
    pub fn answered(&self, chat: &str, row: &Row) -> anyhow::Result<Value> {
        self.reading(chat, voice(row), |chat, names, held| {
            wxread_messages::message(chat, names, row, &held)
        })
    }

    /// What `answer` makes of messages of `chat`, given what reads them:
    /// the chat with the account's own id, the names of its senders, and
    /// whether WeChat holds a media message's file and thumbnail (a voice
    /// message's sound read only when `voiced` says one is among them).
    fn reading<T>(
        &self,
        chat: &str,
        voiced: bool,
        answer: impl FnOnce(&Chat, &Names, &dyn Fn(&Media, &Row) -> wxread_media::Held) -> T,
    ) -> anyhow::Result<T> {
        let account = self.account;
        let names = self.names(chat)?;
        let chat = Chat { id: chat.to_string(), account: self.own() };
        let voices = if voiced {
            media::voices(account, Some(&chat.id), None)?.into_iter().map(|(id, _)| id).collect()
        } else {
            BTreeSet::new()
        };
        let (dir, chat_dir) = (account.dir(), wxread_media::chat_dir(&chat.id));
        let held = |m: &Media, r: &Row| media::held(&dir, m, &chat_dir, r.server_id, &voices);
        Ok(answer(&chat, &names, &held))
    }
}

/// Whether `row` is a voice message, whose sound is in the media databases.
fn voice(row: &Row) -> bool {
    wxread_messages::kinds::split(row.local_type).0 == wxread_messages::kinds::VOICE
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a `Msg_` table named for 32 hex digits is a chat's: one of
    /// another length, or of 32 letters not hex, is passed over.
    #[test]
    fn only_a_table_named_for_a_chats_hash_is_looked_in() {
        let conn = Connection::open_in_memory().unwrap();
        let chat = "a".repeat(32);
        let mut sql = String::from("CREATE TABLE Name2Id (user_name TEXT);");
        for (table, server_id) in [(chat.clone(), 1), ("abc".into(), 2), ("g".repeat(32), 3)] {
            sql += &format!(
                "CREATE TABLE Msg_{table} (local_id INTEGER, server_id INTEGER, local_type INTEGER, sort_seq INTEGER, create_time INTEGER, real_sender_id INTEGER, message_content BLOB, WCDB_CT_message_content INTEGER, packed_info_data BLOB);
                 INSERT INTO Msg_{table} (local_id, server_id) VALUES (7, {server_id});"
            );
        }
        conn.execute_batch(&sql).unwrap();
        let db = MessageDb::of("message_0", conn).unwrap();
        let found = db.anywhere(1).unwrap().expect("the chat's message");
        assert_eq!((found.chat_dir.as_str(), found.row.local_id), (chat.as_str(), 7));
        assert!(db.anywhere(2).unwrap().is_none(), "Msg_abc is no chat's");
        assert!(db.anywhere(3).unwrap().is_none(), "Msg_ggg… is no chat's");
    }
}
