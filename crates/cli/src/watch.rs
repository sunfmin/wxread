//! `wxread watch`: reads each of the account's message databases once,
//! then, as FSEvents says its db_storage changed, only the frames WeChat
//! added to a WAL, and answers each new message of any chat as one JSON
//! line
//! (docs/adr/0019-the-watch-answers-each-new-message-as-a-json-line-read-from-the-wal-as-it-grows.md).
//! What is read stays in memory: no decrypted byte reaches the disk.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, SystemTime};

use anyhow::anyhow;
use notify::Watcher as _;
use rusqlite::{Connection, OptionalExtension as _, params};
use serde_json::Value;
use wxread_messages::Range;
use wxread_schema::CONTACT_DB;
use wxread_sqlcipher::{Mark, PAGE};
use wxread_watch::{Marks, Said};

use crate::account::{self, Account};
use crate::media::MEDIA_DB_PATHS;
use crate::messages::{MESSAGE_DBS, Store, has_table, row, select, sql_of};
use crate::world::World;

/// What the name of a message database of people's and groups' chats starts
/// with: the watch reads those, not official accounts' (`biz_message_<n>`).
pub const WATCHED: &str = "message_";

/// How long after the last change FSEvents told of the watch reads once
/// more, for a write still going on when it was told.
pub const SETTLE: Duration = Duration::from_millis(250);

/// The longest the watch waits for FSEvents before it looks for a change
/// itself: a change FSEvents tells late, as it does under load, is still
/// read within it (docs/adr/0020).
pub const POLL: Duration = Duration::from_secs(1);

/// What `--account` and `--from` said.
pub struct Asked {
    pub account: Option<String>,
    pub from: Option<String>,
}

/// One message database as the watch last read it: its name and path, it
/// decrypted, how far its WAL was read, and its file and WAL as they were
/// then, to tell when either changed.
struct Read {
    name: String,
    path: String,
    plain: Vec<u8>,
    mark: Mark,
    file: Option<(u64, SystemTime)>,
    wal: Option<(u64, SystemTime)>,
}

/// Watches the account of `world` until it fails or is stopped (SIGINT,
/// SIGTERM), writing each line to `out` as it is made.
pub fn run(world: &World, asked: &Asked, out: &mut dyn Write) -> anyhow::Result<()> {
    let from = Range::parse(asked.from.as_deref(), None).map_err(|e| anyhow!(e))?.from;
    let account =
        Account::open(world, asked.account.as_deref(), &[CONTACT_DB, MESSAGE_DBS, MEDIA_DB_PATHS])?;
    // Watched before anything is read, so nothing written while it reads
    // goes unseen.
    let (tx, rx) = mpsc::channel();
    stops(tx.clone());
    // FSEvents hands notify no error once it watches: each event is one.
    let watcher = notify::recommended_watcher(move |_| {
        let _ = tx.send(Woken::Changed);
    })
    .and_then(|mut w| w.watch(account.storage(), notify::RecursiveMode::Recursive).map(|()| w));
    let _watcher = watcher.map_err(|e| unwatched(&account, &e))?;
    let shown = crate::contacts::display_names(&account)?;
    let mut store = Store::with(&account, Vec::new())?;
    let mut reads = Vec::new();
    added(&account, &mut store, &mut reads)?;
    let (mut marks, newest, mut since) = begun(&store, from)?;
    line(out, &wxread_watch::start(from, &newest))?;
    if from.is_some() {
        wxread_watch::in_order(&mut since);
        answer(out, &store, &shown, since)?;
    }
    let mut settling = false;
    loop {
        // Every change since the last read is read at once, and a stop
        // among them ends the watch. FSEvents can say a file changed while
        // WeChat is still writing it, so a read woken by it is followed by
        // one more, SETTLE after the last change, if none comes first; and
        // it can tell late, so with nothing told the watch reads every POLL.
        let wait = if settling { SETTLE } else { POLL };
        let woken = match rx.recv_timeout(wait) {
            Ok(woken) => Some(woken),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        settling = woken.is_some();
        if woken.into_iter().chain(rx.try_iter()).any(|w| matches!(w, Woken::Stopped)) {
            return Ok(());
        }
        let mut changed = added(&account, &mut store, &mut reads)?;
        for read in &mut reads {
            if !changed.contains(&read.name) && refreshed(&account, read)? {
                changed.push(read.name.clone());
                put(&mut store, read)?;
            }
        }
        let mut said = Vec::new();
        for (db, path, conn) in store.dbs().filter(|(db, _, _)| changed.iter().any(|c| c == db)) {
            let sql = sql_of(path);
            for (chat, table) in tables(conn).map_err(&sql)? {
                let mark = marks.of(db, &chat);
                said.extend(rows(conn, db, &chat, &table, mark, None).map_err(&sql)?);
            }
        }
        let new = wxread_watch::past(&mut marks, said);
        answer(out, &store, &shown, new)?;
    }
}

/// What wakes a watch: a change FSEvents saw under db_storage, or a signal
/// to stop.
enum Woken {
    Changed,
    Stopped,
}

/// SIGINT and SIGTERM held from every thread of the run (each one made
/// after this inherits it) and waited for in one of their own, which wakes
/// the watch to stop: a watch stopped ends as an answer does, exit 0.
fn stops(tx: mpsc::Sender<Woken>) {
    // SAFETY: the set is initialised by sigemptyset before it is read, and
    // pthread_sigmask and sigwait are given it and a signal number to fill.
    let set = unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    };
    std::thread::spawn(move || {
        let mut signal = 0;
        // SAFETY: as above.
        unsafe { libc::sigwait(&set, &mut signal) };
        let _ = tx.send(Woken::Stopped);
    });
}

/// The message databases under db_storage now that are not among `reads`,
/// each read whole, put in `store` and added to `reads`; their names.
fn added(
    account: &Account,
    store: &mut Store<'_>,
    reads: &mut Vec<Read>,
) -> anyhow::Result<Vec<String>> {
    let mut added = Vec::new();
    for name in watched(account)? {
        if reads.iter().any(|r| r.name == name) {
            continue;
        }
        if let Some(read) = whole(account, &name)? {
            put(store, &read)?;
            added.push(name);
            reads.push(read);
        }
    }
    Ok(added)
}

/// `read` opened and put in `store`, in place of the one before it.
fn put(store: &mut Store<'_>, read: &Read) -> anyhow::Result<()> {
    let conn = account::opened(&read.path, &read.plain)?;
    store.put(read.name.clone(), read.path.clone(), conn)
}

/// Where a watch starts: the mark of each chat's table, each database with
/// when its newest message was sent, and the messages sent since `--from`.
type Begun = (Marks, Vec<(String, Option<i64>)>, Vec<Said>);

/// Where a watch of the databases in `store` starts, the messages sent
/// since `from` when given.
fn begun(store: &Store<'_>, from: Option<i64>) -> anyhow::Result<Begun> {
    let mut marks = Marks::default();
    let mut newest = Vec::new();
    let mut since = Vec::new();
    for (db, path, conn) in store.dbs() {
        let sql = sql_of(path);
        let mut latest = None;
        for (chat, table) in tables(conn).map_err(&sql)? {
            let held = conn
                .query_row(
                    &format!(
                        "SELECT MAX(local_id), MAX(IFNULL(create_time, 0)) FROM {table} HAVING COUNT(*) > 0"
                    ),
                    [],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
                )
                .optional()
                .map_err(&sql)?;
            if let Some((local_id, at)) = held {
                marks.raise(db, &chat, local_id);
                latest = latest.max(Some(at));
            }
            if from.is_some() {
                since.extend(rows(conn, db, &chat, &table, None, from).map_err(&sql)?);
            }
        }
        newest.push((db.to_string(), latest));
    }
    Ok((marks, newest, since))
}

/// The message databases the watch reads, as they are under db_storage now.
fn watched(account: &Account) -> anyhow::Result<Vec<String>> {
    let all = wxread_messages::message_dbs(&account.databases_now()?);
    Ok(all.into_iter().filter(|name| name.starts_with(WATCHED)).collect())
}

/// Message database `name` read whole, as it is on disk now; None while it
/// is shorter than one page, as one WeChat is making is until its first
/// checkpoint: it is read once it holds a page.
fn whole(account: &Account, name: &str) -> anyhow::Result<Option<Read>> {
    let path = wxread_messages::db_path(name);
    let file = stat(&account.file(&path));
    if file.is_none_or(|(len, _)| len < PAGE as u64) {
        return Ok(None);
    }
    let wal = stat(&account.wal_file(&path));
    let read = account.read(&path)?;
    Ok(Some(Read { name: name.to_string(), path, plain: read.plain, mark: read.mark, file, wal }))
}

/// Whether `read` changed since it was read, read again if so: the frames
/// its WAL holds past its mark laid over it; or, when its file changed
/// (a checkpoint, or WeChat made it again) or its WAL is not the one read
/// (begun again after a checkpoint), read whole again.
fn refreshed(account: &Account, read: &mut Read) -> anyhow::Result<bool> {
    let file = stat(&account.file(&read.path));
    let wal = stat(&account.wal_file(&read.path));
    if file == read.file && wal == read.wal {
        return Ok(false);
    }
    let grown = if file == read.file {
        let bytes = account.wal(&read.path)?;
        let key = account.key(&read.path)?;
        wxread_sqlcipher::grow(key, &mut read.plain, &bytes, read.mark)
    } else {
        None
    };
    let Some(mark) = grown else {
        if let Some(again) = whole(account, &read.name)? {
            *read = again;
        }
        return Ok(true);
    };
    let grew = mark != read.mark;
    (read.mark, read.wal) = (mark, wal);
    Ok(grew)
}

/// The length of file `path` and when it last changed; None when there is
/// none.
fn stat(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// Each chat whose table message database `conn` has, and the table.
fn tables(conn: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    let ids = crate::messages::ids(conn)?;
    let mut found = Vec::new();
    for chat in ids {
        let table = wxread_schema::messages_table(&chat);
        if has_table(conn, &table)? {
            found.push((chat, table));
        }
    }
    Ok(found)
}

/// The rows of chat `chat`'s table `table` in message database `db`: those
/// above `mark` (all, for None), sent at or after `from` when given.
fn rows(
    conn: &Connection,
    db: &str,
    chat: &str,
    table: &str,
    mark: Option<i64>,
    from: Option<i64>,
) -> rusqlite::Result<Vec<Said>> {
    let mut query = conn.prepare(&format!(
        "{} WHERE (?1 IS NULL OR m.local_id > ?1) AND (?2 IS NULL OR IFNULL(m.create_time, 0) >= ?2)",
        select(table)
    ))?;
    let read = query.query_map(params![mark, from], |r| row(db, r))?;
    read.map(|r| r.map(|row| Said { chat: chat.to_string(), row })).collect()
}

/// Each of `said` written to `out` as its line, as `wxread messages`
/// answers it, with its chat named as `shown` names it.
fn answer(
    out: &mut dyn Write,
    store: &Store<'_>,
    shown: &BTreeMap<String, String>,
    said: Vec<Said>,
) -> anyhow::Result<()> {
    for Said { chat, row } in said {
        let message = store.answered(&chat, &row)?;
        line(out, &wxread_watch::message(crate::contacts::named(shown, &chat), message))?;
    }
    Ok(())
}

/// `value` written to `out` as one line, flushed.
fn line(out: &mut dyn Write, value: &Value) -> anyhow::Result<()> {
    writeln!(out, "{value}")?;
    out.flush()?;
    Ok(())
}

/// What a failure of FSEvents to watch `account`'s db_storage says.
fn unwatched(account: &Account, e: &notify::Error) -> anyhow::Error {
    anyhow!(
        "macOS's FSEvents cannot watch {} ({e}): run `wxread doctor`, which names the fix when macOS refuses to let it be read, and run the watch again",
        account.storage().display()
    )
}
