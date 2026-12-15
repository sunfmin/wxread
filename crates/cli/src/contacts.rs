//! `wxread contacts`, `contact` and `group`: read the account's contact
//! database (and for a contact's avatar, its head image database) and
//! print what the contacts crate makes of them.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::anyhow;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use wxread_answer::Limit;
use wxread_contacts::{Contact, Cursor, Group, NoticeRow, Person, Room, Row};
use wxread_schema::{CONTACT_DB, HEAD_IMAGE_DB};

use crate::account::{Account, sql_of};
use crate::world::World;

/// What `contacts` was asked: `--account`, `--query`, `--limit` and
/// `--cursor`.
pub struct Asked {
    pub account: Option<String>,
    pub query: Option<String>,
    pub limit: Option<String>,
    pub cursor: Option<String>,
}

/// What `contacts` answers of `world`.
pub fn list(world: &World, asked: &Asked) -> anyhow::Result<Value> {
    let limit = Limit::parse(asked.limit.as_deref(), "contacts").map_err(|e| anyhow!(e))?;
    let cursor = asked.cursor.as_deref().map(Cursor::parse).transpose().map_err(|e| anyhow!(e))?;
    let account = Account::open(world, asked.account.as_deref(), &[CONTACT_DB, HEAD_IMAGE_DB])?;
    let page = wxread_contacts::page(
        with_avatars(&account)?,
        asked.query.as_deref(),
        cursor.as_ref(),
        limit,
    );
    Ok(json!({
        "account": account.id(),
        "contacts": page.contacts.iter().map(contact_json).collect::<Vec<_>>(),
        "next": page.next.map(|n| n.text()),
    }))
}

/// What `contact <id>` answers of `world`.
pub fn one(world: &World, account: Option<&str>, id: &str) -> anyhow::Result<Value> {
    let account = Account::open(world, account, &[CONTACT_DB, HEAD_IMAGE_DB])?;
    let contact = wxread_contacts::find(&with_avatars(&account)?, id).map_err(|e| anyhow!(e))?;
    Ok(json!({"account": account.id(), "contact": contact_json(&contact)}))
}

/// What `group <id>` answers of `world`.
pub fn group(world: &World, account: Option<&str>, id: &str) -> anyhow::Result<Value> {
    let account = Account::open(world, account, &[CONTACT_DB])?;
    let db = account.database(CONTACT_DB)?;
    let group = Contacts::read(account.id(), &db)?.group(id)?;
    Ok(json!({"account": account.id(), "group": group_json(&group)}))
}

/// The ids of group `id`'s members, as `db`, the account's contact
/// database, lists them now.
pub fn members(db: &Connection, id: &str) -> anyhow::Result<Vec<String>> {
    Ok(room(db, id)?.members)
}

fn contact_json(c: &Contact) -> Value {
    json!({
        "id": c.id,
        "display_name": c.display_name,
        "name": c.name,
        "remark": c.remark,
        "alias": c.alias,
        "signature": c.signature,
        "kind": c.kind.name(),
        "has_avatar": c.has_avatar,
    })
}

fn group_json(g: &Group) -> Value {
    let person = |p: &Person| json!({"id": p.id, "display_name": p.display_name});
    let members: Vec<Value> = g
        .members
        .iter()
        .map(|m| {
            json!({
                "id": m.id,
                "display_name": m.display_name,
                "name": m.name,
                "name_in_group": m.name_in_group,
                "remark": m.remark,
            })
        })
        .collect();
    json!({
        "id": g.id,
        "display_name": g.display_name,
        "name": g.name,
        "remark": g.remark,
        "owner": g.owner.as_ref().map(person),
        "notice": g.notice.as_ref().map(|n| json!({
            "text": n.text,
            "by": n.by.as_ref().map(person),
            "at": n.at,
        })),
        "members": members,
    })
}

/// Only `contacts` and `contact` read the head image database.
fn with_avatars(account: &Account) -> anyhow::Result<wxread_contacts::Contacts> {
    let avatars = held(&account.database(HEAD_IMAGE_DB)?)?;
    let db = account.database(CONTACT_DB)?;
    Ok(Contacts::from_db(account.id(), &db, avatars)?.rows)
}

/// Names, groups and notices from one read of the contact database.
pub(crate) struct Contacts<'a> {
    db: &'a Connection,
    rows: wxread_contacts::Contacts,
    pub(crate) own: String,
}

impl<'a> Contacts<'a> {
    pub(crate) fn read(account: &str, db: &'a Connection) -> anyhow::Result<Self> {
        Self::from_db(account, db, BTreeSet::new())
    }

    fn from_db(account: &str, db: &'a Connection, held: BTreeSet<String>) -> anyhow::Result<Self> {
        let sql = sql_of(CONTACT_DB);
        let mut query = db
            .prepare("SELECT username, alias, nick_name, remark, description FROM contact")
            .map_err(&sql)?;
        let rows: Vec<Row> = query
            .query_map([], |r| {
                let id = r.get::<_, Option<String>>(0)?.unwrap_or_default();
                Ok(Row {
                    has_avatar: held.contains(&id),
                    id,
                    alias: r.get(1)?,
                    name: r.get(2)?,
                    remark: r.get(3)?,
                    signature: r.get(4)?,
                    members: Vec::new(),
                })
            })
            .and_then(Iterator::collect)
            .map_err(&sql)?;
        let mut contacts = wxread_contacts::by_id(rows);
        let own = wxread_messages::names::account_id(account, |id| contacts.contains_key(id));
        for id in wxread_contacts::unnamed_groups(&contacts) {
            let members = wxread_contacts::others(&contacts, &room(db, &id)?, &own);
            if let Some(row) = contacts.get_mut(&id) {
                row.members = members;
            }
        }
        Ok(Self { db, rows: contacts, own })
    }

    pub(crate) fn group(&self, id: &str) -> anyhow::Result<Group> {
        wxread_contacts::group(id, &self.rows, room(self.db, id)?, notice(self.db, id)?, &self.own)
            .map_err(|e| anyhow!(e))
    }

    /// What `chats` needs to name a contact, including an unnamed group.
    pub(crate) fn for_chats(self) -> wxread_chats::Contacts {
        use wxread_chats::Contact;
        self.rows
            .into_iter()
            .map(|(id, r)| {
                (id, Contact { remark: r.remark, nick_name: r.name, members: r.members })
            })
            .collect()
    }

    pub(crate) fn display_names(self) -> BTreeMap<String, String> {
        let contacts = self.rows.into_values().map(wxread_contacts::contact);
        contacts.map(|c| (c.id, c.display_name)).collect()
    }
}

/// What WeChat shows each contact as, by id: its `display_name` as
/// `wxread contacts` answers it, the name every answer shows a person or
/// an account by (in a group, a member's name in it comes before their
/// own; [`wxread_messages::Names`] has that).
pub fn display_names(account: &Account) -> anyhow::Result<BTreeMap<String, String>> {
    let db = account.database(CONTACT_DB)?;
    Ok(Contacts::read(account.id(), &db)?.display_names())
}

/// The chat `id` as an answer names it, shown by `shown`, what
/// [`display_names`] read.
pub fn named(shown: &BTreeMap<String, String>, id: &str) -> Value {
    let shown = shown.get(id).map(String::as_str).filter(|s| !s.is_empty());
    wxread_messages::names::person(Some(id), shown)
}

/// The ids of the contacts `head_image` holds an avatar of.
fn held(db: &Connection) -> anyhow::Result<BTreeSet<String>> {
    let sql =
        |e: rusqlite::Error| anyhow!(wxread_account::not_wechats(HEAD_IMAGE_DB, &e.to_string()));
    let mut query = db
        .prepare("SELECT username FROM head_image WHERE length(image_buffer) > 0")
        .map_err(sql)?;
    let ids = query
        .query_map([], |r| r.get::<_, Option<String>>(0))
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(sql)?;
    Ok(ids.into_iter().flatten().collect())
}

/// Group `id`'s own record and the members `chatroom_member` lists:
/// nothing of either when WeChat keeps none.
fn room(db: &Connection, id: &str) -> anyhow::Result<Room> {
    let sql = sql_of(CONTACT_DB);
    let mut query = db
        .prepare(
            "SELECT m.username FROM chatroom_member r JOIN contact g ON g.id = r.room_id JOIN contact m ON m.id = r.member_id WHERE g.username = ?1",
        )
        .map_err(&sql)?;
    let members: Vec<Option<String>> =
        query.query_map([id], |r| r.get(0)).and_then(Iterator::collect).map_err(&sql)?;
    let (owner, ext_buffer) = db
        .query_row("SELECT owner, ext_buffer FROM chat_room WHERE username = ?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()
        .map_err(&sql)?
        .unwrap_or_default();
    Ok(Room { owner, ext_buffer, members: members.into_iter().flatten().collect() })
}

/// Group `id`'s notice, as `chat_room_info_detail` keeps it.
fn notice(db: &Connection, id: &str) -> anyhow::Result<Option<NoticeRow>> {
    db.query_row(
        "SELECT announcement_, announcement_editor_, announcement_publish_time_ FROM chat_room_info_detail WHERE username_ = ?1",
        [id],
        |r| Ok(NoticeRow { text: r.get(0)?, editor: r.get(1)?, published: r.get(2)? }),
    )
    .optional()
    .map_err(sql_of(CONTACT_DB))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contact_database_without_wechats_tables_is_named_as_not_wechats() {
        let db = Connection::open_in_memory().unwrap();
        let why = members(&db, "9@chatroom").unwrap_err().to_string();
        assert!(why.starts_with("contact/contact.db decrypted is not"), "{why}");
        assert!(why.contains("no such table"), "{why}");
    }
}
