//! Opening one account's databases: each decrypted with its own key into
//! memory, its WAL's committed frames laid over it, and opened from there
//! read-only, so nothing decrypted is written to disk
//! (docs/adr/0003-databases-are-read-in-memory.md).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::time::SystemTime;

use anyhow::anyhow;
use rusqlite::serialize::OwnedData;
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, DatabaseName};
use wxread_keys::Keys;

use crate::world::World;

/// The account a command reads, and the keys of its databases.
pub struct Account {
    id: String,
    storage: PathBuf,
    databases: Result<Vec<String>, String>,
    keys: Keys,
    appdata: Option<PathBuf>,
}

impl Account {
    /// The account `wanted` names, or the one there is, with the keys
    /// supplied; `needed` the databases the command reads, which a refusal
    /// of missing keys names.
    pub fn open(world: &World, wanted: Option<&str>, needed: &[&str]) -> anyhow::Result<Account> {
        let (dir, from) = world.data_dir();
        let listing = world.listing();
        let seen = wxread_account::choose(&dir, from, &listing, wanted).map_err(|e| anyhow!(e))?;
        let keys = wxread_account::keys(&world.keys(), needed).map_err(|e| anyhow!(e))?;
        Ok(Account {
            id: seen.id.clone(),
            storage: PathBuf::from(&seen.db_storage),
            databases: seen.databases.clone(),
            keys,
            appdata: world.appdata(),
        })
    }

    /// The account's id: its directory's name.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Its directory, the one above its db_storage, which its media is
    /// kept under.
    pub fn dir(&self) -> PathBuf {
        self.storage.parent().map_or_else(|| self.storage.clone(), PathBuf::from)
    }

    /// WeChat's Documents, the data directory's parent, which its kvcomm
    /// files are kept under.
    pub fn documents(&self) -> PathBuf {
        let dir = self.dir();
        dir.parent().and_then(|d| d.parent()).map_or(dir.clone(), PathBuf::from)
    }

    /// `%APPDATA%`, which WeChat for Windows keeps its kvcomm files under:
    /// None where it is not set, as on a Mac.
    pub fn appdata(&self) -> Option<&Path> {
        self.appdata.as_deref()
    }

    /// Whether the keys supplied hold one of database `path`.
    pub fn has_key(&self, path: &str) -> bool {
        self.keys.get(path).is_some()
    }

    /// Every database under its db_storage, by its path there.
    pub fn databases(&self) -> anyhow::Result<Vec<String>> {
        self.databases.clone().map_err(|why| anyhow!(wxread_account::unlisted(&self.id, &why)))
    }

    /// Every database under its db_storage now, by its path there: what a
    /// run that stays (the watch) lists again, to find one made since.
    pub fn databases_now(&self) -> anyhow::Result<Vec<String>> {
        crate::world::databases(&self.storage)
            .map_err(|why| anyhow!(wxread_account::unlisted(&self.id, &why)))
    }

    /// Database `path` (`session/session.db`), as it is on disk now with
    /// its WAL, opened from memory and read-only.
    pub fn database(&self, path: &str) -> anyhow::Result<Connection> {
        opened(path, self.read(path)?.plain())
    }

    /// Database `path` as it is on disk now with its WAL, decrypted into
    /// memory, and how far its WAL was read.
    pub fn read(&self, path: &str) -> anyhow::Result<wxread_sqlcipher::Read> {
        let key = self.key(path)?;
        let file = self.storage.join(path);
        let db = std::fs::read(&file).map_err(|e| self.unreadable(path, &e))?;
        let wal = self.wal(path)?;
        wxread_sqlcipher::read(key, &db, &wal)
            .map_err(|r| anyhow!(wxread_account::refused(&self.id, path, r)))
    }

    /// Lays over `read`, database `path` as it was read, what WeChat has
    /// committed to its WAL since, and says whether anything was; None when
    /// the WAL does not go on from there, and the database is to be read
    /// whole again.
    pub fn grow(
        &self,
        path: &str,
        read: &mut wxread_sqlcipher::Read,
    ) -> anyhow::Result<Option<bool>> {
        let wal = self.wal(path)?;
        Ok(read.grow(self.key(path)?, &wal))
    }

    /// How the files of database `path` are on disk now.
    pub fn stamp(&self, path: &str) -> Stamp {
        Stamp { file: stat(&self.storage.join(path)), wal: stat(&self.wal_file(path)) }
    }

    /// The WAL of database `path` as it is on disk now: nothing when it
    /// has none.
    fn wal(&self, path: &str) -> anyhow::Result<Vec<u8>> {
        match std::fs::read(self.wal_file(path)) {
            Ok(wal) => Ok(wal),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(self.unreadable(path, &e)),
        }
    }

    /// The file of database `path`'s WAL.
    fn wal_file(&self, path: &str) -> PathBuf {
        PathBuf::from(format!("{}-wal", self.storage.join(path).display()))
    }

    /// Its db_storage, which every database is under.
    pub fn storage(&self) -> &Path {
        &self.storage
    }

    /// The key of database `path`, or what fixes its lack.
    fn key(&self, path: &str) -> anyhow::Result<&wxread_keys::Key> {
        wxread_account::key_of(&self.keys, &self.id, path).map_err(|e| anyhow!(e))
    }

    fn unreadable(&self, path: &str, e: &std::io::Error) -> anyhow::Error {
        anyhow!(wxread_account::unreadable(&self.id, path, &e.to_string()))
    }
}

/// How a database's file and its WAL are on disk, each by its length and
/// when it last changed (None when there is none): what tells, without
/// reading them, whether either changed since.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub file: Option<(u64, SystemTime)>,
    wal: Option<(u64, SystemTime)>,
}

/// The length of file `path` and when it last changed; None when there is
/// none.
fn stat(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// `plain`, database `path` decrypted, opened from memory and read-only.
pub fn opened(path: &str, plain: &[u8]) -> anyhow::Result<Connection> {
    let sql = sql_of(path);
    let mut conn = Connection::open_in_memory().map_err(&sql)?;
    conn.deserialize(DatabaseName::Main, sqlite_owned(plain)?, true).map_err(&sql)?;
    // What a query sorts stays in memory too.
    conn.execute_batch("PRAGMA temp_store = MEMORY;").map_err(&sql)?;
    Ok(conn)
}

/// What a failure to query database `path` says: that, decrypted, it is
/// not the database WeChat 4.x keeps.
pub(crate) fn sql_of(path: &str) -> impl Fn(rusqlite::Error) -> anyhow::Error + '_ {
    move |e| anyhow!(wxread_account::not_wechats(path, &e.to_string()))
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

/// `bytes` copied into memory SQLite allocated, which a database opened
/// from memory takes and frees.
fn sqlite_owned(bytes: &[u8]) -> anyhow::Result<OwnedData> {
    // SAFETY: sqlite3_malloc64 answers `bytes.len()` writable bytes or
    // null; they are filled before SQLite is handed them, as OwnedData
    // requires memory sqlite3_malloc allocated.
    unsafe {
        let ptr = rusqlite::ffi::sqlite3_malloc64(bytes.len() as u64).cast::<u8>();
        let ptr = NonNull::new(ptr).ok_or_else(|| anyhow!("SQLite could not allocate the {} bytes of a database: free some memory, and run it again", bytes.len()))?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.as_ptr(), bytes.len());
        Ok(OwnedData::from_raw_nonnull(ptr, bytes.len()))
    }
}
