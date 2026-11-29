//! Where a page of a chat's messages starts and ends: which way the chat
//! is read, the stretch of time read, the cursor a page ends at, and the
//! rows a page holds. Every message has one place, so a cursor names one
//! place and each message is on one page.

use wxread_answer::{CURSOR_FLAG, Limit};

use crate::{CHAT_FLAG, FROM_FLAG, OLDEST_FIRST_FLAG, Row, TO_FLAG};

/// Which way a chat is read: newest first, unless `--oldest-first` says
/// from its first message forward.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    NewestFirst,
    OldestFirst,
}

impl Order {
    /// The order `--oldest-first` says, given or not.
    pub fn of(oldest_first: bool) -> Order {
        if oldest_first { Order::OldestFirst } else { Order::NewestFirst }
    }

    /// The other way.
    pub fn reverse(self) -> Order {
        match self {
            Order::NewestFirst => Order::OldestFirst,
            Order::OldestFirst => Order::NewestFirst,
        }
    }
}

/// What a cursor of an [`Order::OldestFirst`] read starts with, so one
/// given with the other order is told apart and refused.
const OLDEST: &str = "oldest";

/// The stretch of time the messages are read from: at or after `from`,
/// before `to`, each in seconds since the epoch, None for no bound.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Range {
    pub from: Option<i64>,
    pub to: Option<i64>,
}

impl Range {
    /// The stretch `--from` and `--to` say, or what fixes them.
    pub fn parse(from: Option<&str>, to: Option<&str>) -> Result<Range, String> {
        let at = |flag: &str, text: Option<&str>| {
            text.map(|text| {
                wxread_answer::seconds(text).ok_or_else(|| {
                    format!(
                        "{flag} {text} is not a time: pass RFC 3339 with its offset (2026-10-20T09:30:00+08:00, 2026-10-20T01:30:00Z), or a date (2026-10-20), its midnight in UTC"
                    )
                })
            })
            .transpose()
        };
        let range = Range { from: at(FROM_FLAG, from)?, to: at(TO_FLAG, to)? };
        match (range.from, range.to) {
            (Some(f), Some(t)) if f >= t => Err(format!(
                "{FROM_FLAG} {} is not before {TO_FLAG} {}: {FROM_FLAG} is the first time read, {TO_FLAG} the time reading stops before; pass a {FROM_FLAG} earlier than {TO_FLAG}",
                from.unwrap_or_default(),
                to.unwrap_or_default()
            )),
            _ => Ok(range),
        }
    }

    /// Whether `at` is within it.
    pub fn holds(&self, at: i64) -> bool {
        self.from.is_none_or(|f| at >= f) && self.to.is_none_or(|t| at < t)
    }
}

/// Where a page ended: the last message it holds, by when it was sent,
/// its order in that second, and its row, and which way it was read. Its
/// text is the `next` an answer gives and `--cursor` takes back: that of
/// an oldest-first read starts `oldest.`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    order: Order,
    create_time: i64,
    sort_seq: i64,
    db: String,
    local_id: i64,
}

impl Cursor {
    /// The cursor `text` writes, for a read in `order`, or what fixes it:
    /// a cursor of the other order is refused, naming the option that
    /// continues it.
    pub fn parse(text: &str, order: Order) -> Result<Cursor, String> {
        let (written, place) = match text.strip_prefix(OLDEST).and_then(|t| t.strip_prefix('.')) {
            Some(place) => (Order::OldestFirst, place),
            None => (Order::NewestFirst, text),
        };
        let parts: Vec<&str> = place.split('.').collect();
        let cursor = match parts.as_slice() {
            [create_time, sort_seq, db, local_id] if !db.is_empty() => {
                match (create_time.parse(), sort_seq.parse(), local_id.parse()) {
                    (Ok(create_time), Ok(sort_seq), Ok(local_id)) => Some(Cursor {
                        order: written,
                        create_time,
                        sort_seq,
                        db: db.to_string(),
                        local_id,
                    }),
                    _ => None,
                }
            }
            _ => None,
        };
        let start = match order {
            Order::NewestFirst => "the newest",
            Order::OldestFirst => "the first",
        };
        match cursor {
            None => Err(format!(
                "{CURSOR_FLAG} {text} is not a `next` that wxread messages answered: pass the `next` of the answer before, with the same {CHAT_FLAG}, or leave {CURSOR_FLAG} out to start at {start} message"
            )),
            Some(c) if c.order != order => Err(match c.order {
                Order::OldestFirst => format!(
                    "{CURSOR_FLAG} {text} is a `next` of an {OLDEST_FIRST_FLAG} read: pass {OLDEST_FIRST_FLAG} with it to read on forward, or leave {CURSOR_FLAG} out to start at {start} message"
                ),
                Order::NewestFirst => format!(
                    "{CURSOR_FLAG} {text} is a `next` of a newest-first read: leave {OLDEST_FIRST_FLAG} out with it to read on back, or leave {CURSOR_FLAG} out to start at {start} message"
                ),
            }),
            Some(c) => Ok(c),
        }
    }

    /// Which way the read it ended was going.
    pub fn order(&self) -> Order {
        self.order
    }

    /// What `next` says of it.
    pub fn text(&self) -> String {
        let place = format!("{}.{}.{}.{}", self.create_time, self.sort_seq, self.db, self.local_id);
        match self.order {
            Order::NewestFirst => place,
            Order::OldestFirst => format!("{OLDEST}.{place}"),
        }
    }

    fn of(row: &Row, order: Order) -> Cursor {
        Cursor {
            order,
            create_time: row.create_time,
            sort_seq: row.sort_seq,
            db: row.db.clone(),
            local_id: row.local_id,
        }
    }

    /// The bound of a row of database `db` that comes after this cursor:
    /// its `(create_time, sort_seq, local_id)` is below the one answered,
    /// newest first, and above it, oldest first.
    pub fn bound_in(&self, db: &str) -> (i64, i64, i64) {
        let local_id = match db.cmp(self.db.as_str()) {
            std::cmp::Ordering::Less => i64::MAX,
            std::cmp::Ordering::Equal => self.local_id,
            std::cmp::Ordering::Greater => i64::MIN,
        };
        (self.create_time, self.sort_seq, local_id)
    }

    /// Whether `row` comes after the message this cursor names, in the
    /// order it was read.
    fn before(&self, row: &Row) -> bool {
        let wanted = match self.order {
            Order::NewestFirst => std::cmp::Ordering::Less,
            Order::OldestFirst => std::cmp::Ordering::Greater,
        };
        order(&Cursor::of(row, self.order), self) == wanted
    }
}

/// Where messages stand, oldest first: by when each was sent, then by its
/// order in that second, then by its database and row, so each has one
/// place.
fn order(a: &Cursor, b: &Cursor) -> std::cmp::Ordering {
    (a.create_time, a.sort_seq, a.db.as_str(), a.local_id).cmp(&(
        b.create_time,
        b.sort_seq,
        b.db.as_str(),
        b.local_id,
    ))
}

/// Where row `a` stands against row `b`, oldest first, as an
/// `--oldest-first` read answers them.
pub fn oldest_first(a: &Row, b: &Row) -> std::cmp::Ordering {
    order(&Cursor::of(a, Order::OldestFirst), &Cursor::of(b, Order::OldestFirst))
}

/// Where a page starts: at a chat's newest or first message, or after the
/// message a cursor names, read on the way it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start<'a> {
    First(Order),
    After(&'a Cursor),
}

impl Start<'_> {
    /// Which way the page is read.
    pub fn order(&self) -> Order {
        match self {
            Start::First(order) => *order,
            Start::After(cursor) => cursor.order,
        }
    }

    /// The cursor it starts after, if any.
    pub fn after(&self) -> Option<&Cursor> {
        match self {
            Start::First(_) => None,
            Start::After(cursor) => Some(cursor),
        }
    }
}

/// Of `rows`, those within `range` past `start`, in the order `start`
/// reads, at most `limit`, and the cursor the next page starts after when
/// there are more.
pub fn rows(
    rows: Vec<Row>,
    range: Range,
    start: Start<'_>,
    limit: Limit,
) -> (Vec<Row>, Option<Cursor>) {
    let way = start.order();
    let after = start.after();
    let mut rows: Vec<Row> = rows
        .into_iter()
        .filter(|r| range.holds(r.create_time) && after.is_none_or(|c| c.before(r)))
        .collect();
    rows.sort_by(|a, b| match way {
        Order::NewestFirst => oldest_first(b, a),
        Order::OldestFirst => oldest_first(a, b),
    });
    let more = rows.len() > limit.get();
    rows.truncate(limit.get());
    let next = if more { rows.last().map(|r| Cursor::of(r, way)) } else { None };
    (rows, next)
}
