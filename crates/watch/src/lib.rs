//! What `wxread watch` answers of the rows it read
//! (docs/adr/0019-the-watch-answers-each-new-message-as-a-json-line-read-from-the-wal-as-it-grows.md):
//! which are new, past the mark of their chat's table, in the order they
//! are answered, and the lines it answers. The effect crate reads the rows
//! and makes each message's object as `wxread messages` does; nothing here
//! reads or writes.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use wxread_answer::rfc3339;
use wxread_messages::Row;

/// A row read, and the chat whose table it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub chat: String,
    pub row: Row,
}

/// Of each chat's table in each message database, the highest row
/// answered: a row above it is new, whatever its time, since SQLite's
/// AUTOINCREMENT never gives a row's `local_id` again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks(BTreeMap<(String, String), i64>);

impl Marks {
    /// The mark of chat `chat`'s table in message database `db`: None for
    /// one never read, all of whose rows are new.
    pub fn of(&self, db: &str, chat: &str) -> Option<i64> {
        self.0.get(&(db.to_string(), chat.to_string())).copied()
    }

    /// The mark of chat `chat`'s table in `db` raised to `local_id`, if it
    /// is below it.
    pub fn raise(&mut self, db: &str, chat: &str, local_id: i64) {
        let mark = self.0.entry((db.to_string(), chat.to_string())).or_insert(local_id);
        if *mark < local_id {
            *mark = local_id;
        }
    }

    /// Whether `said` is above its table's mark.
    fn past(&self, said: &Said) -> bool {
        self.of(&said.row.db, &said.chat).is_none_or(|mark| said.row.local_id > mark)
    }
}

/// Of `read`, the rows above their tables' marks in `marks`, each once, in
/// the order they are answered ([`in_order`]); `marks` raised past them.
pub fn past(marks: &mut Marks, read: Vec<Said>) -> Vec<Said> {
    let mut new: Vec<Said> = read.into_iter().filter(|s| marks.past(s)).collect();
    in_order(&mut new);
    new.dedup_by(|a, b| {
        a.chat == b.chat && a.row.db == b.row.db && a.row.local_id == b.row.local_id
    });
    for said in &new {
        marks.raise(&said.row.db, &said.chat, said.row.local_id);
    }
    new
}

/// `said` in the order the watch answers it: oldest first, by when each was
/// sent, then its order in that second, then its database and row, as
/// `wxread messages --oldest-first` answers them, then its chat.
pub fn in_order(said: &mut [Said]) {
    said.sort_by(|a, b| wxread_messages::oldest_first(&a.row, &b.row).then(a.chat.cmp(&b.chat)));
}

/// The line a watch starts with: where it starts, `from` (seconds since
/// the epoch) when given, and each message database with when the newest
/// message it held was sent (None when it held none).
pub fn start(from: Option<i64>, databases: &[(String, Option<i64>)]) -> Value {
    let databases: Vec<Value> = databases
        .iter()
        .map(|(db, newest)| json!({"database": db, "newest": newest.and_then(rfc3339)}))
        .collect();
    json!({"start": {"from": from.and_then(rfc3339), "databases": databases}})
}

/// The line of one new message: `message` as `wxread messages` answers it,
/// and in it the chat it was said in, `chat` (`{id, display_name}`).
pub fn message(chat: Value, mut message: Value) -> Value {
    if let Some(fields) = message.as_object_mut() {
        fields.insert("chat".into(), chat);
    }
    json!({"message": message})
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn said(chat: &str, db: &str, local_id: i64, create_time: i64) -> Said {
        Said {
            chat: chat.into(),
            row: Row {
                db: db.into(),
                local_id,
                server_id: local_id,
                local_type: 1,
                sort_seq: create_time * 1000,
                create_time,
                sender: None,
                content: Vec::new(),
                compressed: None,
                packed: Vec::new(),
            },
        }
    }

    fn ids(said: &[Said]) -> Vec<(&str, &str, i64)> {
        said.iter().map(|s| (s.chat.as_str(), s.row.db.as_str(), s.row.local_id)).collect()
    }

    #[test]
    fn what_is_above_each_tables_mark_is_new_oldest_first() {
        let mut marks = Marks::default();
        marks.raise("message_0", "amy", 2);
        marks.raise("message_0", "bob", 5);
        let read = vec![
            said("amy", "message_0", 2, 100),
            said("amy", "message_0", 3, 300),
            said("bob", "message_0", 5, 50),
            said("bob", "message_0", 6, 200),
            // A table never read: all of it is new.
            said("cat", "message_1", 1, 250),
        ];
        let mut after = marks.clone();
        let new = past(&mut after, read.clone());
        assert_eq!(
            ids(&new),
            [("bob", "message_0", 6), ("cat", "message_1", 1), ("amy", "message_0", 3)]
        );
        assert_eq!(after.of("amy", "message_0"), None, "a mark is of a database's chat");
        assert_eq!(after.of("message_0", "amy"), Some(3));
        assert_eq!(after.of("message_1", "cat"), Some(1));
        // Read again, nothing is new: none answered twice.
        assert_eq!(past(&mut after, read), vec![]);
    }

    /// A row above its table's mark is new whenever it was sent, and each
    /// database's table has a mark of its own: a row of one is answered
    /// though another's holds the same id, or a mark above it.
    #[test]
    fn a_row_written_late_or_of_another_database_is_new() {
        let mut marks = Marks::default();
        marks.raise("message_0", "amy", 7);
        let read = vec![
            said("amy", "message_1", 4, 2),
            said("amy", "message_1", 8, 1),
            said("amy", "message_0", 8, 1),
        ];
        let new = past(&mut marks, read);
        assert_eq!(
            ids(&new),
            [("amy", "message_0", 8), ("amy", "message_1", 8), ("amy", "message_1", 4)]
        );
    }

    #[test]
    fn a_mark_is_never_lowered() {
        let mut marks = Marks::default();
        marks.raise("message_0", "amy", 7);
        marks.raise("message_0", "amy", 3);
        assert_eq!(marks.of("message_0", "amy"), Some(7));
    }

    #[test]
    fn in_order_is_oldest_first_then_by_chat() {
        let mut read = vec![
            said("bob", "message_0", 1, 300),
            said("cat", "message_0", 2, 100),
            said("amy", "message_0", 2, 100),
        ];
        in_order(&mut read);
        assert_eq!(
            ids(&read),
            [("amy", "message_0", 2), ("cat", "message_0", 2), ("bob", "message_0", 1)]
        );
    }

    #[test]
    fn the_lines_are_one_object_each() {
        let start = start(
            Some(1_760_000_000),
            &[("message_0".into(), Some(1_760_000_100)), ("message_1".into(), None)],
        );
        assert_eq!(
            start,
            json!({"start": {"from": "2025-10-09T08:53:20Z", "databases": [
                {"database": "message_0", "newest": "2025-10-09T08:55:00Z"},
                {"database": "message_1", "newest": null},
            ]}})
        );
        let line = message(
            json!({"id": "amy", "display_name": "Amy"}),
            json!({"id": "1", "kind": "text"}),
        );
        assert_eq!(
            line,
            json!({"message": {"id": "1", "kind": "text", "chat": {"id": "amy", "display_name": "Amy"}}})
        );
    }

    #[test]
    fn a_message_that_is_no_object_is_answered_as_it_is() {
        assert_eq!(message(json!({"id": "amy"}), json!(null)), json!({"message": null}));
    }

    proptest! {
        #[test]
        fn read_in_any_parts_each_row_is_answered_once(
            rows in proptest::collection::vec((0usize..3, 1i64..40, 0i64..50), 0..30),
            cut in 0usize..30,
        ) {
            let chats = ["amy", "bob", "cat"];
            let mut rows: Vec<Said> =
                rows.into_iter().map(|(c, id, t)| said(chats[c], "message_0", id, t)).collect();
            rows.sort_by_key(|s| (s.chat.clone(), s.row.local_id));
            rows.dedup_by(|a, b| a.chat == b.chat && a.row.local_id == b.row.local_id);
            // What a table holds at the first read is a prefix of it by row.
            let first: Vec<Said> = rows.iter().filter(|s| (s.row.local_id as usize) < cut).cloned().collect();
            let mut marks = Marks::default();
            let a = past(&mut marks, first);
            let b = past(&mut marks, rows.clone());
            let mut answered = ids(&a);
            answered.extend(ids(&b));
            answered.sort();
            let mut all = ids(&rows);
            all.sort();
            prop_assert_eq!(answered, all);
        }
    }
}
