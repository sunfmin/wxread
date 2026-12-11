//! The keys of an account's databases, in the shape `wxread keys` answers
//! them and `wechat-cli init` writes its `all_keys.json`: one JSON object of
//! each database's path under `db_storage` (`message/message_0.db`) to
//! `{"enc_key": <64 hex digits>, "salt": <32 hex digits>}`. WeChat for Mac
//! 4.x keys each database apart, so a database is opened only by its own
//! entry. Entries whose name starts with `_` are a tool's own notes, and
//! passed over, as are [`NOTES`], the notes `wxread keys` answers beside the
//! keys.

use std::collections::BTreeMap;

use flux_rs::attrs::*;
use serde_json::{Value, json};

/// How many bytes a key is, and how many hex digits a key is and a salt is
/// (16 bytes), in the shape the keys are written and read.
pub const KEY_BYTES: usize = 32;
pub const KEY_HEX: usize = KEY_BYTES * 2;
pub const SALT_HEX: usize = 32;

/// The fields `wxread keys` answers beside the keys, on Windows: the screen
/// WeChat was on as the capture started, and the databases it left
/// unkeyed. Reading the answer back passes over them.
pub const WECHAT_STATE: &str = "wechat_state";
pub const UNKEYED: &str = "unkeyed";
pub const NOTES: [&str; 2] = [WECHAT_STATE, UNKEYED];

/// One database's key, and the salt its first page starts with when the
/// keys say it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub enc_key: [u8; KEY_BYTES],
    pub salt: Option<[u8; 16]>,
}

impl Key {
    /// A key of these bytes, with this salt (as `wxread keys` answers it,
    /// always knowing the salt) or without one.
    pub fn new(enc_key: [u8; KEY_BYTES], salt: Option<[u8; 16]>) -> Key {
        Key { enc_key, salt }
    }

    /// This key as one `{"enc_key", "salt"}` object: the salt is left out
    /// when there is none.
    pub fn to_value(&self) -> Value {
        match self.salt {
            Some(salt) => json!({"enc_key": encode(&self.enc_key), "salt": encode(&salt)}),
            None => json!({"enc_key": encode(&self.enc_key)}),
        }
    }
}

/// Every database the keys open, by its path under `db_storage`, `/`
/// between its parts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keys(BTreeMap<String, Key>);

impl Keys {
    /// The keys of these databases, each by its path under `db_storage`;
    /// the last of any one path wins.
    pub fn of(entries: impl IntoIterator<Item = (String, Key)>) -> Keys {
        Keys(entries.into_iter().collect())
    }

    /// The keys as one JSON object of each database's path to its key, the
    /// shape `parse` reads and `wechat-cli init` writes its `all_keys.json`.
    pub fn to_value(&self) -> Value {
        Value::Object(self.0.iter().map(|(path, key)| (path.clone(), key.to_value())).collect())
    }

    /// The keys in `text`, or every fault in it at once, each saying which
    /// entry and what is wrong with it.
    pub fn parse(text: &str) -> Result<Keys, Vec<String>> {
        let all: BTreeMap<String, Value> = match serde_json::from_str(text) {
            Ok(all) => all,
            Err(e) => {
                return Err(vec![format!(
                    "the keys are not one JSON object of each database's path to its key ({e})"
                )]);
            }
        };
        let mut keys = BTreeMap::new();
        let mut faults = Vec::new();
        for (path, entry) in all.into_iter().filter(|(path, _)| !is_note(path)) {
            match entry_key(&entry) {
                Ok(key) => {
                    keys.insert(path.replace('\\', "/"), key);
                }
                Err(why) => faults.push(format!("the key of {path} {why}")),
            }
        }
        if faults.is_empty() { Ok(Keys(keys)) } else { Err(faults) }
    }

    /// The key of database `path` (`message/message_0.db`), if there is one.
    pub fn get(&self, path: &str) -> Option<&Key> {
        self.0.get(path)
    }

    /// How many databases the keys open.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Whether an entry of the keys is a note rather than a database's key.
fn is_note(name: &str) -> bool {
    name.starts_with('_') || NOTES.contains(&name)
}

/// The key one entry holds, or what is wrong with it.
fn entry_key(entry: &Value) -> Result<Key, &'static str> {
    let Some(entry) = entry.as_object() else {
        return Err("is not an object {\"enc_key\", \"salt\"}");
    };
    let enc_key = match entry.get("enc_key").and_then(Value::as_str) {
        None => return Err("has no enc_key"),
        Some(hex) => key32(hex).ok_or("is not 64 hex digits")?,
    };
    let salt = match entry.get("salt") {
        None | Some(Value::Null) => None,
        Some(salt) => {
            Some(salt.as_str().and_then(salt16).ok_or("has a salt of other than 32 hex digits")?)
        }
    };
    Ok(Key { enc_key, salt })
}

/// A database key written as 64 hex digits (a string).
fn key32(hex: &str) -> Option<[u8; KEY_BYTES]> {
    decode_key(hex.as_bytes())
}

/// A salt written as 32 hex digits (a string).
fn salt16(hex: &str) -> Option<[u8; 16]> {
    let mut out = [0u8; 16];
    unhex(hex.as_bytes(), &mut out).then_some(out)
}

/// A database key written as 64 hex digits, from the bytes of those digits:
/// the shape the running WeChat holds it in. `None` for anything else.
pub fn decode_key(hex: &[u8]) -> Option<[u8; KEY_BYTES]> {
    let mut out = [0u8; KEY_BYTES];
    unhex(hex, &mut out).then_some(out)
}

/// `bytes` written as hex, two lower-case digits a byte: how a key and a
/// salt are answered.
pub fn encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Fills `out` from the hex digits `digits`, two a byte, and says whether
/// `digits` was exactly that: as many digit pairs as `out` has bytes, and
/// nothing else.
fn unhex(digits: &[u8], out: &mut [u8]) -> bool {
    if !digits.len().is_multiple_of(2) || digits.len() / 2 != out.len() {
        return false;
    }
    for (&[hi, lo], byte) in digits.as_chunks::<2>().0.iter().zip(out.iter_mut()) {
        match (digit(hi), digit(lo)) {
            (Some(hi), Some(lo)) => *byte = hi * 16 + lo,
            _ => return false,
        }
    }
    true
}

/// The value of one hex digit, either case: below sixteen, so two of them
/// make a byte.
#[spec(fn(u8) -> Option<u8{v: v < 16}>)]
fn digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899AABBCCDDEEFF";

    #[test]
    fn the_keys_are_read_in_all_keys_jsons_shape() {
        let text = format!(
            r#"{{"message\\message_0.db": {{"enc_key": "{KEY}", "salt": "000102030405060708090a0b0c0d0e0f"}},
                "contact/contact.db": {{"enc_key": "{KEY}"}},
                "_db_dir": "/somewhere", "wechat_state": "qr", "unkeyed": ["a.db"]}}"#
        );
        let keys = Keys::parse(&text).unwrap();
        assert_eq!(keys.len(), 2);
        let key = keys.get("message/message_0.db").unwrap();
        assert_eq!(key.enc_key[..4], [0x00, 0x11, 0x22, 0x33]);
        assert_eq!(key.enc_key[31], 0xff);
        assert_eq!(key.salt.unwrap()[15], 0x0f);
        assert_eq!(keys.get("contact/contact.db").unwrap().salt, None);
        assert_eq!(keys.get("_db_dir"), None);
    }

    #[test]
    fn every_fault_is_named_at_once() {
        let text = format!(
            r#"{{"a.db": {{"enc_key": "abc"}}, "b.db": {{}}, "c.db": "x",
                "d.db": {{"enc_key": "{KEY}", "salt": "zz"}}, "e.db": {{"enc_key": "{KEY}"}}}}"#
        );
        let faults = Keys::parse(&text).unwrap_err();
        assert_eq!(
            faults,
            [
                "the key of a.db is not 64 hex digits",
                "the key of b.db has no enc_key",
                "the key of c.db is not an object {\"enc_key\", \"salt\"}",
                "the key of d.db has a salt of other than 32 hex digits",
            ]
        );
    }

    #[test]
    fn text_that_is_not_one_object_is_one_fault() {
        for text in ["", "[]", "{\"a\": 1", "not json"] {
            let faults = Keys::parse(text).unwrap_err();
            assert_eq!(faults.len(), 1, "{text}");
            assert!(faults[0].starts_with("the keys are not one JSON object"), "{text}");
        }
    }

    #[test]
    fn found_keys_are_answered_in_the_shape_parse_reads_back() {
        let keys = Keys::of([
            ("message/message_0.db".to_string(), Key::new([0x11; 32], Some([0x22; 16]))),
            ("contact/contact.db".to_string(), Key::new([0x33; 32], None)),
        ]);
        let value = keys.to_value();
        assert_eq!(value["message/message_0.db"]["enc_key"], "11".repeat(32));
        assert_eq!(value["message/message_0.db"]["salt"], "22".repeat(16));
        assert_eq!(value["contact/contact.db"]["enc_key"], "33".repeat(32));
        assert_eq!(value["contact/contact.db"].get("salt"), None);
        // What `wxread keys` answers is exactly what `parse` reads back.
        assert_eq!(Keys::parse(&value.to_string()).unwrap(), keys);
    }

    proptest! {
        #[test]
        fn a_key_written_in_hex_reads_back(key: [u8; 32], upper: bool) {
            let hex: String = encode(&key);
            let hex = if upper { hex.to_uppercase() } else { hex };
            prop_assert_eq!(key32(&hex), Some(key));
            prop_assert_eq!(decode_key(hex.as_bytes()), Some(key));
        }

        #[test]
        fn anything_but_64_hex_digits_is_no_key(text in "\\PC{0,70}") {
            let is_key = text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit());
            prop_assert_eq!(key32(&text).is_some(), is_key);
        }
    }
}
