//! An account's media where WeChat keeps it on this Mac: whether a
//! message's file and thumbnail are there, their bytes (an image decrypted
//! in memory, a sticker fetched from WeChat's CDN into memory), and the
//! one file a command writes, at `--out` and nowhere else.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::anyhow;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use wxread_media::image::{
    self, APPDATA_KVCOMM_DIRS, APPDATA_RADIUMS, ImageKey, KVCOMM_DIRS, RADIUM,
};
use wxread_media::{Held, Media, OUT_FLAG};
use wxread_schema::MEDIA_DBS;

use crate::account::Account;

/// The media databases, as a refusal of missing keys names them.
pub const MEDIA_DB_PATHS: &str = "message/media_<n>.db";

/// Where curl is: macOS's own (docs/adr/0001-macos-only-and-apache-2.md).
const CURL: &str = "/usr/bin/curl";
/// curl's exit when the server answered an HTTP error, with `--fail`.
const HTTP_ERROR: i32 = 22;

/// The directories under `dir`, the newest name first: its months
/// (`2026-10`), under `msg/attach` its chats, or whatever names they have
/// (a radium's 32 hex digits on Windows).
fn months(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    all.sort();
    all.reverse();
    all
}

/// The files of `media`, a message of the chat whose directory is
/// `chat_dir`, under the account directory `dir` that are its file, or
/// with `thumbnail` its thumbnail: the one to take, if one is there.
fn find(dir: &Path, media: &Media, chat_dir: &str, thumbnail: bool) -> Option<PathBuf> {
    let shelf = dir.join(media.shelf(chat_dir)?);
    let names = media.names(thumbnail);
    let sized = |path: PathBuf| {
        std::fs::metadata(&path).ok().filter(|m| m.is_file()).map(|m| (path, m.len()))
    };
    let (mut found, mut copies) = (Vec::new(), Vec::new());
    for month in months(&shelf) {
        found.extend(names.iter().filter_map(|name| sized(month.join(name))));
        if thumbnail {
            continue;
        }
        let entries = std::fs::read_dir(&month).into_iter().flatten().flatten();
        copies.extend(
            entries
                .filter(|e| e.file_name().to_str().is_some_and(|n| media.copy(n)))
                .filter_map(|e| sized(e.path())),
        );
    }
    media.pick(&found, &copies, |p| std::fs::read(p).ok()).cloned()
}

/// Whether WeChat holds `media`'s file and thumbnail, a message of the
/// chat whose directory is `chat_dir` with server id `server_id`, under
/// the account directory `dir`, `voices` the server ids of the chat's
/// voice messages the media databases hold. A sticker's file is held when
/// its message names its address on WeChat's CDN, which is not fetched to
/// tell.
pub fn held(
    dir: &Path,
    media: &Media,
    chat_dir: &str,
    server_id: i64,
    voices: &BTreeSet<i64>,
) -> Held {
    let file = match media {
        Media::Voice => voices.contains(&server_id),
        Media::Sticker { url, .. } => url.is_some(),
        _ => find(dir, media, chat_dir, false).is_some(),
    };
    let thumbnail = media.has_thumbnail().then(|| find(dir, media, chat_dir, true).is_some());
    Held { file, thumbnail }
}

/// The account's media databases, by their path under db_storage.
fn media_dbs(account: &Account) -> anyhow::Result<Vec<String>> {
    let mut found: Vec<(u32, String)> = account
        .databases()?
        .into_iter()
        .filter_map(|path| {
            let n = path.strip_prefix(MEDIA_DBS)?.strip_suffix(".db")?;
            let n = n.parse().ok().filter(|_| n.bytes().all(|b| b.is_ascii_digit()))?;
            Some((n, path))
        })
        .collect();
    found.sort();
    Ok(found.into_iter().map(|(_, path)| path).collect())
}

/// The voice messages of `chat` the media databases hold, or with
/// `server_id` that one: each one's server id and its sound, as WeChat keeps it.
pub fn voices(
    account: &Account,
    chat: Option<&str>,
    server_id: Option<i64>,
) -> anyhow::Result<Vec<(i64, Vec<u8>)>> {
    let mut all = Vec::new();
    for path in media_dbs(account)? {
        let conn = account.database(&path)?;
        let sql = |e: rusqlite::Error| anyhow!(wxread_account::not_wechats(&path, &e.to_string()));
        all.extend(voice_rows(&conn, chat, server_id).map_err(sql)?);
    }
    Ok(all)
}

fn voice_rows(
    conn: &Connection,
    chat: Option<&str>,
    server_id: Option<i64>,
) -> rusqlite::Result<Vec<(i64, Vec<u8>)>> {
    let mut query = conn.prepare(
        "SELECT IFNULL(v.svr_id, 0), v.voice_data FROM VoiceInfo v LEFT JOIN Name2Id n ON n.rowid = v.chat_name_id
         WHERE (?1 IS NULL OR n.user_name = ?1) AND (?2 IS NULL OR v.svr_id = ?2) AND length(v.voice_data) > 0",
    )?;
    query.query_map(params![chat, server_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
}

/// The account's image key, found as wxkey finds it: derived from a
/// kvcomm file's code and the account's id, the one that opens the
/// account's first image sealed under one, a message's, else a favorite's
/// thumbnail, else a Moment's image; None when none does.
fn image_key(account: &Account) -> Option<ImageKey> {
    let attach = account.dir().join("msg/attach");
    let images = months(&attach).into_iter().flat_map(|chat| months(&chat)).map(|m| m.join("Img"));
    let thumbs = months(&account.dir().join(wxread_favorites::SHELF).join("thumb"));
    let moments = months(&account.dir().join("cache"))
        .into_iter()
        .flat_map(|month| months(&month.join("Sns/Img")));
    let sample = images.chain(thumbs).chain(moments).find_map(|dir| {
        let mut files: Vec<PathBuf> =
            std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        files.sort();
        files.into_iter().find_map(|p| std::fs::read(p).ok().filter(|d| image::needs_key(d)))
    })?;
    let codes: BTreeSet<u32> = kvcomm_dirs(account)
        .iter()
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
        .filter_map(|e| image::kvcomm_code(e.file_name().to_str()?))
        .collect();
    let codes: Vec<u32> = codes.into_iter().collect();
    let own = wxread_messages::names::account_id(account.id(), |_| true);
    image::image_key(&codes, &[own.as_str(), account.id()], &sample)
}

/// `rel`, its parts parted by `/`, under `root`: each part joined on its
/// own, so the path has this platform's separators throughout.
fn under(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |path, part| path.join(part))
}

/// The directories WeChat's kvcomm files may be in: under its Documents,
/// where WeChat for Mac keeps them, and under `%APPDATA%` when it is set,
/// where WeChat for Windows does.
fn kvcomm_dirs(account: &Account) -> Vec<PathBuf> {
    let documents = account.documents();
    let mut dirs: Vec<PathBuf> = KVCOMM_DIRS.iter().map(|d| under(&documents, d)).collect();
    dirs.extend(months(&under(&documents, RADIUM)).into_iter().map(|m| m.join("kvcomm")));
    if let Some(appdata) = account.appdata() {
        dirs.extend(APPDATA_KVCOMM_DIRS.iter().map(|d| under(appdata, d)));
        for radium in APPDATA_RADIUMS {
            dirs.extend(months(&under(appdata, radium)).into_iter().map(|m| m.join("kvcomm")));
        }
    }
    dirs
}

/// Where a refusal says the kvcomm files are looked for, and whether it is
/// WeChat for Windows's place: under `%APPDATA%` when it is set, else under
/// Documents.
fn kvcomm_place(account: &Account) -> (PathBuf, bool) {
    match account.appdata() {
        Some(appdata) => (under(appdata, APPDATA_KVCOMM_DIRS[0]), true),
        None => (under(&account.documents(), KVCOMM_DIRS[0]), false),
    }
}

/// The requested file or thumbnail of a message or note item. Stickers
/// come from the CDN separately. A message image must decode as an image.
pub(crate) fn message_bytes(
    account: &Account,
    media: &Media,
    chat_dir: &str,
    server_id: i64,
    thumbnail: bool,
) -> anyhow::Result<Option<Vec<u8>>> {
    if let Media::Voice = media {
        return Ok(voices(account, None, Some(server_id))?
            .into_iter()
            .next()
            .map(|(_, sound)| sound));
    }
    let Some(path) = find(&account.dir(), media, chat_dir, thumbnail) else {
        return Ok(None);
    };
    let dat = read(&path)?;
    if !media.sealed() {
        return Ok(Some(dat));
    }
    let key = key_of(account, &dat)?;
    image::decrypt(&dat, key.as_ref()).map(Some).map_err(|r| {
        anyhow!(wxread_media::image_refused(&path.display().to_string(), r, "the message"))
    })
}

/// A Moment's cached file or thumbnail. Its images may already be plain.
pub(crate) fn moment_bytes(
    account: &Account,
    media: &Media,
    thumbnail: bool,
    source: &str,
) -> anyhow::Result<Option<Vec<u8>>> {
    let Some(path) = find(&account.dir(), media, "", thumbnail) else {
        return Ok(None);
    };
    if media.sealed() { unsealed(account, &path, source).map(Some) } else { read(&path).map(Some) }
}

/// A favorite's item or its thumbnail. Even a note or PDF may be sealed.
pub(crate) fn favorite_bytes(
    account: &Account,
    stored: &wxread_favorites::Stored,
    thumbnail: bool,
    source: &str,
) -> anyhow::Result<Option<Vec<u8>>> {
    let name = if thumbnail { stored.thumbnail.as_ref() } else { Some(&stored.file) };
    name.map(|n| account.dir().join(n))
        .filter(|p| p.is_file())
        .map(|p| unsealed(account, &p, source))
        .transpose()
}

/// A file as it is, unsealed in memory when WeChat sealed it.
fn unsealed(account: &Account, path: &Path, source: &str) -> anyhow::Result<Vec<u8>> {
    let dat = read(path)?;
    if !image::is_sealed(&dat) {
        return Ok(dat);
    }
    let key = key_of(account, &dat)?;
    image::unseal(&dat, key.as_ref())
        .map_err(|r| anyhow!(wxread_media::image_refused(&path.display().to_string(), r, source)))
}

/// Only a file that needs an image key looks for one.
fn key_of(account: &Account, dat: &[u8]) -> anyhow::Result<Option<ImageKey>> {
    if !image::needs_key(dat) {
        return Ok(None);
    }
    let found = image_key(account).ok_or_else(|| {
        let (place, windows) = kvcomm_place(account);
        anyhow!(wxread_media::no_image_key(account.id(), &place.display().to_string(), windows))
    })?;
    Ok(Some(found))
}

/// The bytes of WeChat's file at `path`.
pub fn read(path: &Path) -> anyhow::Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| {
        anyhow!(
            "{} cannot be read ({e}): run `wxread doctor`, which names the fix of macOS refusing to let it be read",
            path.display()
        )
    })
}

/// A sticker fetched from WeChat's CDN at `url` into memory: None when
/// the CDN answers that it serves none there.
pub fn fetch(url: &str) -> anyhow::Result<Option<Vec<u8>>> {
    let out = Command::new(CURL)
        .args(["--silent", "--show-error", "--fail", "--location", "--max-time", "30", "--"])
        .arg(url)
        .output()
        .map_err(|e| anyhow!("{CURL} could not be run ({e}): wxread fetches stickers with macOS's own curl; restore it, then run this again"))?;
    match out.status.code() {
        Some(0) => Ok(Some(out.stdout)),
        Some(HTTP_ERROR) => Ok(None),
        _ => Err(anyhow!(
            "WeChat's CDN could not be reached for the sticker at {url} ({}): check this Mac's network, then run this again",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
    }
}

/// Writes `bytes` to `out`, and answers what is there: its path, size,
/// SHA-256 and content type. A file that already holds them is left as it
/// is, so a second run changes nothing.
pub fn write(out: &Path, bytes: &[u8]) -> anyhow::Result<Value> {
    let path = std::path::absolute(out).map_err(|e| {
        anyhow!("{OUT_FLAG} {} is not a path ({e}): pass a file's path", out.display())
    })?;
    match std::fs::metadata(&path) {
        Ok(meta) if meta.is_dir() => {
            return Err(anyhow!(
                "{OUT_FLAG} {} is a directory: pass the path of the file to write, in it or anywhere",
                path.display()
            ));
        }
        Ok(_) if std::fs::read(&path).is_ok_and(|held| held == bytes) => {}
        _ => std::fs::write(&path, bytes).map_err(|e| {
            let fix = if e.kind() == ErrorKind::NotFound {
                "create the directory it is in, or pass a path in one that exists"
            } else {
                "pass a path this user may write"
            };
            anyhow!("{OUT_FLAG} {} cannot be written ({e}): {fix}", path.display())
        })?,
    }
    Ok(json!({
        "path": path.display().to_string(),
        "size": bytes.len(),
        "sha256": format!("{:x}", Sha256::digest(bytes)),
        "content_type": wxread_media::content_type(bytes),
    }))
}
