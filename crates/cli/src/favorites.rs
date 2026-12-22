//! `wxread favorites`: reads what the account saved out of its favorites
//! database and its contacts' names out of its contact database, looks for
//! the files of the page's favorites where WeChat keeps them, and prints
//! the page the favorites crate makes of them. For `wxread file get`,
//! [`stored`] resolves an account and a favorite's file id to the item's
//! kind and the paths of its file and optional thumbnail.

use std::collections::BTreeSet;

use anyhow::anyhow;
use rusqlite::Connection;
use serde_json::{Value, json};
use wxread_answer::Limit;
use wxread_favorites::{Cursor, FileId, Row, Seen, Stored};
use wxread_schema::{CONTACT_DB, FAVORITE_DB};

use crate::account::{Account, sql_of};
use crate::world::World;

/// What `--account`, `--limit` and `--cursor` said.
pub struct Asked {
    pub account: Option<String>,
    pub limit: Option<String>,
    pub cursor: Option<String>,
}

/// What favorites answers of `world`.
pub fn run(world: &World, asked: &Asked) -> anyhow::Result<Value> {
    let limit = Limit::parse(asked.limit.as_deref(), "favorites").map_err(|e| anyhow!(e))?;
    let cursor = asked.cursor.as_deref().map(Cursor::parse).transpose().map_err(|e| anyhow!(e))?;
    let account = Account::open(world, asked.account.as_deref(), &[CONTACT_DB, FAVORITE_DB])?;
    let Some(db) = database(&account)? else {
        return Ok(json!({ "account": account.id(), "favorites": [], "next": null }));
    };
    let rows = rows(&db, None)?;
    let page = wxread_favorites::page(rows, cursor.as_ref(), limit);
    let names = crate::contacts::display_names(&account)?;
    let own = wxread_messages::names::account_id(account.id(), |id| names.contains_key(id));
    let dir = account.dir();
    let held: BTreeSet<String> = page
        .rows
        .iter()
        .flat_map(wxread_favorites::paths)
        .filter(|p| dir.join(p).is_file())
        .collect();
    let seen = Seen { own: &own, names: &names, held: &held };
    let favorites: Vec<Value> =
        page.rows.iter().map(|row| wxread_favorites::favorite(row, &seen)).collect();
    Ok(json!({
        "account": account.id(),
        "favorites": favorites,
        "next": page.next.map(|n| n.text()),
    }))
}

/// Where WeChat stores the file named by `id` for this account.
/// An absent database, favorite or item gives the same refusal. An item
/// that carries no file is refused by kind. The caller checks which files
/// WeChat has downloaded.
pub fn stored(account: &Account, id: &FileId) -> anyhow::Result<Stored> {
    let no_such = || anyhow!(wxread_favorites::no_such_file(id, account.id()));
    let db = database(account)?.ok_or_else(no_such)?;
    let row = rows(&db, Some(id.favorite))?.into_iter().next().ok_or_else(no_such)?;
    wxread_favorites::stored(&row, &id.item)
        .map_err(|kind| anyhow!(wxread_favorites::not_media(id, kind)))?
        .ok_or_else(no_such)
}

/// The favorites database, opened: None when the account has none, as
/// one that never saved anything may not; a refusal naming how to get its
/// key when the keys hold none of it.
fn database(account: &Account) -> anyhow::Result<Option<Connection>> {
    if !account.databases()?.iter().any(|d| d == FAVORITE_DB) {
        return Ok(None);
    }
    if !account.has_key(FAVORITE_DB) {
        return Err(anyhow!(wxread_favorites::no_key(FAVORITE_DB, account.id())));
    }
    account.database(FAVORITE_DB).map(Some)
}

/// Every favorite in `db`, or with `id` that one alone.
fn rows(db: &Connection, id: Option<i64>) -> anyhow::Result<Vec<Row>> {
    let sql = sql_of(FAVORITE_DB);
    let mut query = db
        .prepare(
            "SELECT local_id, IFNULL(type, 0), IFNULL(update_time, 0), IFNULL(content, ''), fromusr, realchatname
             FROM fav_db_item WHERE ?1 IS NULL OR local_id = ?1",
        )
        .map_err(&sql)?;
    query
        .query_map([id], |r| {
            Ok(Row {
                local_id: r.get(0)?,
                fav_type: r.get(1)?,
                update_time: r.get(2)?,
                content: r.get(3)?,
                from: r.get(4)?,
                sender: r.get(5)?,
            })
        })
        .and_then(Iterator::collect)
        .map_err(sql)
}

/// What the help says of a favorite of `kind`: its object's fields, and
/// what each holds. Every kind has its line: a kind added without one does
/// not compile.
pub(crate) fn kind_help(kind: wxread_favorites::Kind) -> &'static str {
    use wxread_favorites::Kind;
    match kind {
        Kind::Text => "`{text}`",
        Kind::Link => {
            "`{title, summary, url, cover, source}`: source the site or official account it is from."
        }
        Kind::Image => "`{file_id, size, file_present, thumbnail_present}`",
        Kind::Video => "`{file_id, size, seconds, file_present, thumbnail_present}`",
        Kind::Voice => {
            "`{file_id, size, length_ms, file_present, thumbnail_present}`: its file as WeChat recorded it."
        }
        Kind::File => "`{file_id, size, name, extension, file_present, thumbnail_present}`",
        Kind::Location => "`{latitude, longitude, name, address}`",
        Kind::Music => "`{title, summary, url, audio_url}`",
        Kind::ChatHistory => {
            "`{title, summary, items: [{kind, <kind>, sender, at, type}]}`: each message saved, in order, as its kind with the fields above (a chat history saved in it with its own items); sender `{id, display_name}`, shown as WeChat shows their contact, else by the name the history gives; at when it was said, type WeChat's number for it."
        }
        Kind::Note => {
            "`{items: [{kind, <kind>, sender, at, type}]}`: each part of the note, in order: its paragraphs (text), images, files, places; its body as WeChat renders it is a file of extension htm, written by `wxread file get`."
        }
        Kind::MiniProgram => "`{title, app, app_id, path}`",
        Kind::Channels => "`{title, author, summary}`: a post of 视频号.",
        Kind::Unknown => {
            "`{}`: anything else, read from content and type; a favorite whose XML does not read is its kind by its type with its fields null, never an error."
        }
    }
}

/// WeChat's numbers of a favorite's kinds, or of its items', as the help
/// gives them: "1 text, 2 image, …", in WeChat's order.
pub(crate) fn numbered(types: &[(i64, wxread_favorites::Kind)]) -> String {
    let named = types.iter().map(|(n, kind)| format!("{n} {}", kind.name()));
    named.collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_favorites_database_without_wechats_tables_is_named_as_not_wechats() {
        let db = Connection::open_in_memory().unwrap();
        let why = rows(&db, Some(1)).unwrap_err().to_string();
        assert!(why.starts_with("favorite/favorite.db decrypted is not"), "{why}");
        assert!(why.contains("(no such table: "), "{why}");
        assert!(why.contains("https://github.com/sunfmin/wxread/issues"), "whom to tell: {why}");
    }
}
