//! `wxread watch`: reads each of the account's message databases once,
//! then, as FSEvents says its db_storage changed (or a [`LOOK`] passes
//! with no word from it), only the frames WeChat
//! added to a WAL, and answers each new message of any chat as one JSON
//! line
//! (docs/adr/0019-the-watch-answers-each-new-message-as-a-json-line-read-from-the-wal-as-it-grows.md).
//! What is read stays in memory: no decrypted byte reaches the disk.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use anyhow::anyhow;
use notify::Watcher as _;
use serde_json::Value;
use wxread_messages::Range;
use wxread_schema::CONTACT_DB;
use wxread_sqlcipher::{Mark, PAGE};
use wxread_watch::{Marks, Said};

use crate::account::{self, Account};
use crate::media::MEDIA_DB_PATHS;
use crate::store::{MESSAGE_DBS, MessageDb, Store};
use crate::world::World;

/// What the name of a message database of people's and groups' chats starts
/// with: the watch reads those, not official accounts' (`biz_message_<n>`).
pub const WATCHED: &str = "message_";

/// How long after the last change FSEvents told of the watch reads once
/// more, for a write still going on when it was told.
pub const SETTLE: Duration = Duration::from_millis(250);

/// The longest the watch waits with no word from FSEvents before it looks
/// at the files itself: FSEvents tells late when the machine is busy, and a
/// look that finds nothing changed is two `stat`s a database.
pub const LOOK: Duration = Duration::from_secs(1);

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
    let _watcher = watcher.map_err(|e| unwatched(account.storage(), &e))?;
    let shown = crate::contacts::display_names(&account)?;
    let contact_db = account.database(CONTACT_DB)?;
    let mut store = Store::empty(&account, &contact_db)?;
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
        // one more, SETTLE after the last change, if none comes first.
        let wait = if settling { SETTLE } else { LOOK };
        let woken = match rx.recv_timeout(wait) {
            Ok(woken) => Some(woken),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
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
        for db in store.dbs().iter().filter(|db| changed.iter().any(|c| c == db.name())) {
            for chat in db.chats([]) {
                said.extend(above(db, &chat, marks.of(db.name(), &chat), None)?);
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
#[cfg(unix)]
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

/// The same stop on Windows, where it is Ctrl+C and Ctrl+Break (and the
/// console closing) that the run is asked to end by: a console control
/// handler wakes the watch to stop, so it too ends exit 0 instead of being
/// killed. Windows runs the handler on a thread of its own, so it only sends.
#[cfg(not(unix))]
fn stops(tx: mpsc::Sender<Woken>) {
    use std::sync::{Mutex, OnceLock};

    // The handler is a bare C callback with no state of its own, so the sender
    // reaches it through this static. One watch runs per process.
    static SENDER: OnceLock<Mutex<Option<mpsc::Sender<Woken>>>> = OnceLock::new();
    let _ = SENDER.get_or_init(|| Mutex::new(None)).lock().map(|mut s| *s = Some(tx));

    unsafe extern "system" fn handler(_ctrl_type: u32) -> i32 {
        if let Some(lock) = SENDER.get()
            && let Ok(guard) = lock.lock()
            && let Some(tx) = guard.as_ref()
        {
            let _ = tx.send(Woken::Stopped);
            return 1; // handled: do not run the default, which would kill us
        }
        0
    }
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(
            handler: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }
    // SAFETY: a valid handler function pointer, added (1) to this process's
    // handler list; the call only registers it.
    unsafe {
        SetConsoleCtrlHandler(Some(handler), 1);
    }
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
    store.put(MessageDb::of(&read.name, conn)?);
    Ok(())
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
    for db in store.dbs() {
        let mut latest = None;
        for chat in db.chats([]) {
            if let Some((local_id, at)) = db.last(&chat)? {
                marks.raise(db.name(), &chat, local_id);
                latest = latest.max(Some(at));
            }
            if from.is_some() {
                since.extend(above(db, &chat, None, from)?);
            }
        }
        newest.push((db.name().to_string(), latest));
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

/// The rows of `chat` in `db` above `mark`, sent at or after `from`, as
/// [`MessageDb::above`] reads them.
fn above(
    db: &MessageDb,
    chat: &str,
    mark: Option<i64>,
    from: Option<i64>,
) -> anyhow::Result<impl Iterator<Item = Said>> {
    let rows = db.above(chat, mark, from)?;
    Ok(rows.into_iter().map(move |row| Said { chat: chat.to_string(), row }))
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

/// What a failure of FSEvents to watch an account's db_storage, `storage`,
/// says.
fn unwatched(storage: &Path, e: &notify::Error) -> anyhow::Error {
    anyhow!(
        "macOS's FSEvents cannot watch {} ({e}): run `wxread doctor`, which names the fix when macOS refuses to let it be read, and run the watch again",
        storage.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_db_storage_fsevents_will_not_watch_is_named_with_why_and_the_fix() {
        let storage = Path::new("/Users/u/Library/Containers/WeChat/wxid_a/db_storage");
        let said = unwatched(storage, &notify::Error::generic("refused")).to_string();
        assert!(said.contains(&storage.display().to_string()), "{said}");
        assert!(said.contains("(refused)"), "{said}");
        assert!(said.contains("run `wxread doctor`"), "{said}");
    }
}
