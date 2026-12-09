//! `wxread file get` and `wxread avatar`: find one media message's file
//! (or its thumbnail) where WeChat keeps it, or a note's item's, or a
//! favorite's, or a Moment's, or a contact's avatar in the head image
//! database, and write it at `--out` as the file it is.

use std::path::{Path, PathBuf};

use anyhow::anyhow;
use rusqlite::OptionalExtension as _;
use serde_json::{Value, json};
use wxread_favorites::FileId;
use wxread_media::Media;
use wxread_messages::{Chat, Kind, note};
use wxread_moments::MediaId;
use wxread_schema::{CONTACT_DB, FAVORITE_DB, HEAD_IMAGE_DB, SNS_DB};

use crate::account::{Account, sql_of};
use crate::media::{self, MEDIA_DB_PATHS};
use crate::store::{Found, MESSAGE_DBS, MessageDb};
use crate::world::World;

/// What `file get` was asked: the message, whether its thumbnail, where
/// to write it, and the account.
pub struct Asked {
    pub id: String,
    pub thumbnail: bool,
    pub out: PathBuf,
    pub account: Option<String>,
}

/// What `file get` answers of `world`.
pub fn get(world: &World, asked: &Asked) -> anyhow::Result<Value> {
    if wxread_favorites::is_file_id(&asked.id) {
        return favorite(world, asked);
    }
    if note::is_file_id(&asked.id) {
        return note_item(world, asked);
    }
    if let Some(id) = MediaId::parse(&asked.id) {
        return moment(world, asked, id);
    }
    let server_id: i64 = asked
        .id
        .parse()
        .ok()
        .filter(|n| *n != 0)
        .ok_or_else(|| anyhow!(wxread_media::not_an_id(&asked.id)))?;
    let account = Account::open(world, asked.account.as_deref(), &[MESSAGE_DBS, MEDIA_DB_PATHS])?;
    let found = find(&account, server_id)?
        .ok_or_else(|| anyhow!(wxread_media::no_such_message(&asked.id, account.id())))?;
    let chat = Chat { id: found.chat.clone(), account: account.id().to_string() };
    let media = wxread_messages::media_of(&chat, &found.row).map_err(|kind| match kind {
        Kind::Note => anyhow!(note::not_media(&asked.id)),
        kind => anyhow!(wxread_media::not_media(&asked.id, kind.name())),
    })?;
    fetched(&account, &found, &media, asked)
}

/// What `file get note:<message>:<item>` answers of `world`: the file of
/// that item of the note the message sent, or its thumbnail, found under
/// the note's own directory in the chat's.
fn note_item(world: &World, asked: &Asked) -> anyhow::Result<Value> {
    let id =
        note::FileId::parse(&asked.id).ok_or_else(|| anyhow!(note::not_a_file_id(&asked.id)))?;
    let account = Account::open(world, asked.account.as_deref(), &[MESSAGE_DBS])?;
    let no_such = || anyhow!(note::no_such_item(&id, account.id()));
    let found = find(&account, id.message)?.ok_or_else(no_such)?;
    let chat = Chat { id: found.chat.clone(), account: account.id().to_string() };
    let media = note::item(&chat, &found.row, &id.item)
        .map_err(|kind| anyhow!(note::not_a_file(&id, kind)))?
        .ok_or_else(no_such)?;
    fetched(&account, &found, &media, asked)
}

/// What `file get` answers of `media`, the file of the message `found` or
/// of an item of its note: written at `--out`, or missing, with what makes
/// WeChat fetch it.
fn fetched(
    account: &Account,
    found: &Found,
    media: &Media,
    asked: &Asked,
) -> anyhow::Result<Value> {
    let server_id = found.row.server_id;
    if asked.thumbnail && !media.has_thumbnail() {
        return Err(anyhow!(wxread_media::no_thumbnail(media.kind(), &asked.id)));
    }
    if let Media::Sticker { md5, url } = media {
        return sticker(&asked.id, md5.as_deref(), url.as_deref(), &asked.out);
    }
    let at = wxread_answer::rfc3339(found.row.create_time).unwrap_or_default();
    let mut key = None;
    let bytes = |thumbnail: bool, key: &mut _| -> anyhow::Result<Option<Vec<u8>>> {
        match media {
            Media::Voice => Ok(media::voices(account, None, Some(server_id))?
                .into_iter()
                .next()
                .map(|(_, sound)| sound)),
            _ => match media::find(&account.dir(), media, &found.chat_dir, thumbnail) {
                Some(path) if media.sealed() => media::decrypted(account, &path, key).map(Some),
                Some(path) => media::read(&path).map(Some),
                None => Ok(None),
            },
        }
    };
    if let Some(bytes) = bytes(asked.thumbnail, &mut key)? {
        return media::write(&asked.out, &bytes);
    }
    // A note's item is fetched by opening its message.
    let message = server_id.to_string();
    if asked.thumbnail {
        let fix = wxread_media::thumbnail_fix(media.kind(), &message, &found.chat, &at);
        return Ok(missing(None, &fix));
    }
    let thumbnail = if media.has_thumbnail() { bytes(true, &mut key)? } else { None };
    let written = thumbnail.map(|t| media::write(&asked.out, &t)).transpose()?;
    let fix = wxread_media::fetch_fix(media.kind(), &message, &found.chat, &at, written.is_some());
    Ok(missing(written, &fix))
}

/// What `file get` answers of `world` for `id`, one of a Moment's media.
fn moment(world: &World, asked: &Asked, id: MediaId) -> anyhow::Result<Value> {
    let account = Account::open(world, asked.account.as_deref(), &[CONTACT_DB, SNS_DB])?;
    let no_moment = || anyhow!(wxread_moments::no_such_moment(&asked.id, account.id()));
    if !account.databases()?.iter().any(|d| d == SNS_DB) {
        return Err(no_moment());
    }
    let row = crate::moments::one(&account.database(SNS_DB)?, id.tid())?.ok_or_else(no_moment)?;
    let names = crate::contacts::display_names(&account)?;
    let moment = wxread_moments::moment(&row, &names);
    let medium = moment
        .media
        .get(id.place)
        .ok_or_else(|| anyhow!(wxread_moments::no_such_medium(&asked.id, moment.media.len())))?;
    let media = medium
        .file
        .as_ref()
        .ok_or_else(|| anyhow!(wxread_moments::not_a_file(&asked.id, &moment.id)))?;
    let author = Some(moment.author.display_name.as_str())
        .filter(|n| !n.is_empty())
        .unwrap_or(&moment.author.id);
    let at = moment.at.as_deref().unwrap_or("an unknown time");
    let source = format!("{author}'s Moment of {at} (in WeChat's Moments)");
    let mut key = None;
    let dir = account.dir();
    // Both a Moment's kinds, image and video, have a thumbnail.
    let mut bytes = |thumbnail: bool| -> anyhow::Result<Option<Vec<u8>>> {
        match media::find(&dir, media, "", thumbnail) {
            Some(path) if media.sealed() => {
                media::unsealed(&account, &path, &mut key, &source).map(Some)
            }
            Some(path) => media::read(&path).map(Some),
            None => Ok(None),
        }
    };
    if let Some(bytes) = bytes(asked.thumbnail)? {
        return media::write(&asked.out, &bytes);
    }
    let thumbnail = if asked.thumbnail { None } else { bytes(true)? };
    let written = thumbnail.map(|t| media::write(&asked.out, &t)).transpose()?;
    let fix = wxread_media::moment_fix(media.kind(), &asked.id, author, at, written.is_some());
    Ok(missing(written, &fix))
}

/// What `file get fav:<favorite>:<item>` answers of `world`: the
/// favorite's item's file, or its thumbnail, unsealed when WeChat sealed
/// it.
fn favorite(world: &World, asked: &Asked) -> anyhow::Result<Value> {
    let id = FileId::parse(&asked.id)
        .ok_or_else(|| anyhow!(wxread_favorites::not_a_file_id(&asked.id)))?;
    let account = Account::open(world, asked.account.as_deref(), &[FAVORITE_DB])?;
    let no_such = || anyhow!(wxread_favorites::no_such_file(&id, account.id()));
    let db = crate::favorites::database(&account)?.ok_or_else(no_such)?;
    let row = crate::favorites::row(&db, id.favorite)?.ok_or_else(no_such)?;
    let stored = wxread_favorites::stored(&row, &id.item)
        .map_err(|kind| anyhow!(wxread_favorites::not_media(&id, kind)))?
        .ok_or_else(no_such)?;
    if asked.thumbnail && stored.thumbnail.is_none() {
        return Err(anyhow!(wxread_favorites::no_thumbnail(&id, stored.kind)));
    }
    let source = format!("favorite {} (in Favorites, 收藏)", id.favorite);
    let dir = account.dir();
    let mut key = None;
    let mut bytes = |path: Option<&String>| -> anyhow::Result<Option<Vec<u8>>> {
        match path.map(|p| dir.join(p)).filter(|p| p.is_file()) {
            Some(p) => media::unsealed(&account, &p, &mut key, &source).map(Some),
            None => Ok(None),
        }
    };
    let wanted = if asked.thumbnail { stored.thumbnail.as_ref() } else { Some(&stored.file) };
    if let Some(bytes) = bytes(wanted)? {
        return media::write(&asked.out, &bytes);
    }
    if asked.thumbnail {
        return Ok(missing(None, &wxread_favorites::fetch_fix(&id, stored.kind, true, false)));
    }
    let thumbnail = bytes(stored.thumbnail.as_ref())?;
    let written = thumbnail.map(|t| media::write(&asked.out, &t)).transpose()?;
    let fix = wxread_favorites::fetch_fix(&id, stored.kind, false, written.is_some());
    Ok(missing(written, &fix))
}

/// The answer of a file WeChat does not hold: the thumbnail written in its
/// place, if any, and what makes WeChat fetch it.
fn missing(thumbnail: Option<Value>, fix: &str) -> Value {
    json!({ "missing": true, "thumbnail": thumbnail, "fix": fix })
}

/// A sticker fetched from WeChat's CDN, checked against its MD5, written
/// at `out`; missing when there is nowhere to fetch it from.
fn sticker(id: &str, md5: Option<&str>, url: Option<&str>, out: &Path) -> anyhow::Result<Value> {
    let missing = |served| missing(None, &wxread_media::sticker_fix(id, served));
    let Some(url) = url else {
        return Ok(missing(false));
    };
    let Some(bytes) = media::fetch(url)? else {
        return Ok(missing(true));
    };
    if let Some(md5) = md5
        && !wxread_media::is_sticker(&bytes, md5)
    {
        return Err(anyhow!(
            "what WeChat's CDN served at {url} is not sticker {id}: its MD5 is not {md5}, the one its message names. Run this again later; nothing was written to {}",
            out.display()
        ));
    }
    media::write(out, &bytes)
}

/// The message of server id `server_id` in the account's message
/// databases, with its chat.
fn find(account: &Account, server_id: i64) -> anyhow::Result<Option<Found>> {
    for db in MessageDb::all(account)? {
        if let Some(found) = db?.anywhere(server_id)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// What `avatar <id>` answers of `world`.
pub fn avatar(world: &World, account: Option<&str>, id: &str, out: &Path) -> anyhow::Result<Value> {
    let account = Account::open(world, account, &[CONTACT_DB, HEAD_IMAGE_DB])?;
    let image: Option<Vec<u8>> = account
        .database(HEAD_IMAGE_DB)?
        .query_row("SELECT image_buffer FROM head_image WHERE username = ?1", [id], |r| r.get(0))
        .optional()
        .map_err(sql_of(HEAD_IMAGE_DB))?
        .flatten()
        .filter(|b: &Vec<u8>| !b.is_empty());
    if let Some(image) = image {
        return media::write(out, &image);
    }
    let known: Option<i64> = account
        .database(CONTACT_DB)?
        .query_row("SELECT 1 FROM contact WHERE username = ?1", [id], |r| r.get(0))
        .optional()
        .map_err(sql_of(CONTACT_DB))?;
    if known.is_none() {
        return Err(anyhow!(wxread_contacts::unknown(id)));
    }
    Ok(missing(None, &wxread_media::avatar_fix(id)))
}
