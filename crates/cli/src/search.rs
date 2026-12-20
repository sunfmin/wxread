//! `wxread search`: reads WeChat's full-text index of the chats' messages
//! where the account has one, the rows it found and the rows it has not
//! indexed out of the message databases, and the names out of the contact
//! database, and prints the page the search crate makes of them.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::anyhow;
use rusqlite::Connection;
use serde_json::{Value, json};
use wxread_answer::Limit;
use wxread_media::Media;
use wxread_messages::{Names, Order, Range, Row};
use wxread_schema::{CONTACT_DB, FTS_CONTENT, MESSAGE_FTS_DB};
use wxread_search::{BY_INDEX, BY_MESSAGE, Cursor, Db, Entry, Found, Index, Indexed, Query};

use crate::account::Account;
use crate::contacts::Contacts;
use crate::media;
use crate::store::{MESSAGE_DBS, Part, Store};
use crate::world::World;

/// What `<text>`, `--account`, `--chat`, `--from`, `--to`, `--limit` and
/// `--cursor` said.
pub struct Asked {
    pub text: Option<String>,
    pub account: Option<String>,
    pub chat: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub limit: Option<String>,
    pub cursor: Option<String>,
}

type Parsed<'a> = (String, Query, Limit, Range, Option<Cursor>, Option<&'a str>);

fn parse(asked: &Asked) -> anyhow::Result<Parsed<'_>> {
    let text = asked.text.clone().unwrap_or_default();
    let query = Query::parse(&text).map_err(|e| anyhow!(e))?;
    let limit = Limit::parse(asked.limit.as_deref(), "messages").map_err(|e| anyhow!(e))?;
    let range = Range::parse(asked.from.as_deref(), asked.to.as_deref()).map_err(|e| anyhow!(e))?;
    let cursor = asked.cursor.as_deref().map(Cursor::parse).transpose().map_err(|e| anyhow!(e))?;
    let only = asked.chat.as_deref().filter(|c| !c.is_empty());
    Ok((text, query, limit, range, cursor, only))
}

/// An account's message databases, full-text index and contact names,
/// opened once so several searches can run against them.
pub struct Searcher<'a> {
    account: &'a Account,
    store: Store<'a>,
    dbs: Vec<Db>,
    own: String,
    index: Index,
    entries: Vec<Entry>,
    searched: &'static str,
    shown_chats: BTreeMap<String, String>,
}

impl<'a> Searcher<'a> {
    /// Opens `account`'s message databases and full-text index using `contact_db`.
    pub fn open(
        account: &'a Account,
        contact_db: &'a Connection,
        only: Option<&str>,
    ) -> anyhow::Result<Searcher<'a>> {
        let databases = account.databases()?;
        let store = Store::open(account, contact_db)?;
        let mut dbs = Vec::new();
        for db in store.dbs() {
            let chats = db.chats(store.contacts().chain(only));
            dbs.push(Db { name: db.name().to_string(), stamp: db.stamp()?, chats });
        }
        if let Some(chat) = only
            && store.holding(chat).is_empty()
        {
            return Err(anyhow!(wxread_messages::no_such_chat(chat, account.id())));
        }
        let own = store.own();
        let (index, entries, searched) = if databases.iter().any(|d| d == MESSAGE_FTS_DB) {
            let (index, entries) = index(&account.database(MESSAGE_FTS_DB)?, &dbs)?;
            (index, entries, BY_INDEX)
        } else {
            (Index::default(), Vec::new(), BY_MESSAGE)
        };
        let shown_chats = Contacts::read(account.id(), contact_db)?.display_names();
        Ok(Searcher { account, store, dbs, own, index, entries, searched, shown_chats })
    }

    /// What search answers for `asked` against the opened databases.
    pub fn search(&self, asked: &Asked) -> anyhow::Result<Value> {
        self.answer(parse(asked)?)
    }

    fn answer(
        &self,
        (text, query, limit, range, cursor, only): Parsed<'_>,
    ) -> anyhow::Result<Value> {
        let mut found = Vec::new();
        // What the index found, each row read where it says, until a page's
        // worth and one more is there: what it found past them is older.
        for hit in self.index.hits(&query, self.entries.clone(), only, range, cursor.as_ref()) {
            if found.len() > limit.get() {
                break;
            }
            let Some(db) = self.store.dbs().iter().find(|db| db.name() == hit.db) else { continue };
            let row = db.by_local_id(&hit.chat, hit.local_id)?;
            if let Some(row) = row.filter(|r| hit.is(r)) {
                found.push(Found { chat: hit.chat, row, matched: hit.matched });
            }
        }
        // What the index does not hold, read message by message, newest first,
        // until a page's worth and one more is found.
        for (db, Db { name, chats, .. }) in self.store.dbs().iter().zip(&self.dbs) {
            for chat in chats.iter().filter(|c| only.is_none_or(|o| o == *c)) {
                let unindexed = Part {
                    range,
                    order: Order::NewestFirst,
                    after: cursor.as_ref().map(|c| c.below_in(chat, name)),
                    without: self.index.covered(chat, name),
                };
                found.extend(db.find(chat, &unindexed, limit.get() + 1, |row| {
                    wxread_search::found(&query, &self.own, chat, row)
                })?);
            }
        }
        let page = wxread_search::page(found, range, cursor.as_ref(), limit);
        let mut names: BTreeMap<String, Names> = BTreeMap::new();
        // A voice message has no text to be found by, so no voice is on the
        // page and the media databases are not read.
        let (dir, voices) = (self.account.dir(), BTreeSet::new());
        let mut messages = Vec::new();
        for f in &page.found {
            if !names.contains_key(&f.chat) {
                names.insert(f.chat.clone(), self.store.names(&f.chat)?);
            }
            let chat_dir = wxread_media::chat_dir(&f.chat);
            let held = |m: &Media, r: &Row| media::held(&dir, m, &chat_dir, r.server_id, &voices);
            let shown = &names[&f.chat];
            let chat_name = self.shown_chats.get(&f.chat).map(String::as_str);
            messages.push(wxread_search::answer(f, &self.own, shown, chat_name, &held));
        }
        Ok(json!({
            "account": self.account.id(),
            "own_id": self.own,
            "query": text,
            "searched": self.searched,
            "messages": messages,
            "next": page.next.map(|n| n.text()),
        }))
    }
}

/// What search answers of `world`.
pub fn run(world: &World, asked: &Asked) -> anyhow::Result<Value> {
    let parsed = parse(asked)?;
    let account =
        Account::open(world, asked.account.as_deref(), &[CONTACT_DB, MESSAGE_DBS, MESSAGE_FTS_DB])?;
    let contact_db = account.database(CONTACT_DB)?;
    Searcher::open(&account, &contact_db, parsed.5)?.answer(parsed)
}

/// Every table a database has, by name.
fn tables(conn: &Connection) -> rusqlite::Result<BTreeSet<String>> {
    let mut query = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let names = query.query_map([], |r| r.get::<_, String>(0))?;
    names.collect()
}

/// WeChat's index in `fts`, over the message databases `dbs`, and every
/// entry it holds.
fn index(fts: &Connection, dbs: &[Db]) -> anyhow::Result<(Index, Vec<Entry>)> {
    let sql =
        |e: rusqlite::Error| anyhow!(wxread_account::not_wechats(MESSAGE_FTS_DB, &e.to_string()));
    let sessions: BTreeMap<i64, String> = fts
        .prepare("SELECT rowid, username FROM name2id WHERE username IS NOT NULL")
        .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
        .map_err(sql)?;
    let ranges: Vec<Indexed> = fts
        .prepare("SELECT session_id, db_time_stamp, start_local_id, end_local_id FROM message_fts_v4_range WHERE session_id IS NOT NULL AND db_time_stamp IS NOT NULL AND start_local_id IS NOT NULL AND end_local_id IS NOT NULL")
        .and_then(|mut q| {
            q.query_map([], |r| {
                Ok(Indexed { session: r.get(0)?, stamp: r.get(1)?, first: r.get(2)?, last: r.get(3)? })
            })?
            .collect()
        })
        .map_err(sql)?;
    let index = Index::new(sessions, &ranges, dbs);
    let mut entries = Vec::new();
    for table in tables(fts).map_err(sql)? {
        let number = table.strip_prefix(FTS_CONTENT.0).and_then(|t| t.strip_suffix(FTS_CONTENT.1));
        if !number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
            continue;
        }
        let mut query = fts
            .prepare(&format!(
                "SELECT c0, c4, c1, IFNULL(c2, 0), IFNULL(c6, 0) FROM '{table}' WHERE c0 IS NOT NULL AND c1 IS NOT NULL AND c4 IS NOT NULL"
            ))
            .map_err(sql)?;
        let rows = query
            .query_map([], |r| {
                Ok(Entry {
                    text: String::from_utf8_lossy(&crate::account::bytes(r.get(0)?)).into_owned(),
                    session: r.get(1)?,
                    local_id: r.get(2)?,
                    sort_seq: r.get(3)?,
                    create_time: r.get(4)?,
                })
            })
            .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            .map_err(sql)?;
        entries.extend(rows);
    }
    Ok((index, entries))
}

/// What a message of `kind` is searched by, as WeChat indexes it; or, for
/// a kind WeChat does not index, `Err` with what it is. Every kind has its
/// line: a kind added without one does not compile.
pub(crate) fn searched_by(kind: wxread_messages::Kind) -> Result<&'static str, &'static str> {
    use wxread_messages::Kind;
    match kind {
        Kind::Text => Ok("its words."),
        Kind::Quote => Ok("its reply's words, not what it quotes."),
        Kind::Link => Ok("its title and summary."),
        Kind::File => Ok("its name."),
        Kind::Location => Ok("its name and address."),
        Kind::Card => Ok("the name the card gives the contact it shares."),
        Kind::Forward => Ok("its title and what each message in it says."),
        Kind::Note => Ok(
            "the words of its paragraphs, and its places' names and addresses and its files' names.",
        ),
        Kind::Solitaire => Ok("all a 接龙 shows: its title and each entry, numbered."),
        Kind::Transfer | Kind::RedPacket => Ok("its memo."),
        Kind::GroupNotice => Ok("its text: a group's notice posted into its chat."),
        Kind::Image | Kind::Video | Kind::Voice | Kind::Sticker => {
            Err("media, whose words WeChat does not index.")
        }
        Kind::Call => Err(
            "a voice or video call, `{medium, state, seconds, text}`: voice or video, connected, cancelled, declined or missed, and how many seconds a connected one lasted.",
        ),
        Kind::Recall | Kind::Nudge | Kind::Join | Kind::Leave | Kind::Renamed | Kind::System => {
            Err("one of WeChat's notices.")
        }
        Kind::Unknown => Err("a message wxread does not read the kind of."),
    }
}
