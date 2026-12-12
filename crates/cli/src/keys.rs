//! `wxread keys`: captures every database's key from the running WeChat with
//! Frida and prints them (docs/adr/0005-keys-from-the-crypto-call.md). The
//! capture is [`crate::capture`]'s; this reads the first page of each database
//! and asks [`wxread_crack`] which captured keys open which databases. As each
//! key is captured it proves it against the databases present then and reports
//! the one it opens on stderr, so a long capture counts up as it goes, and the
//! capture stops once the keys stop coming rather than running out the window
//! ([`crate::capture`]); the one JSON object on stdout, the authoritative
//! answer, is still printed once at the end. On Windows it first says which
//! screen WeChat is on ([`wxread_crack::WechatState`]), and the answer
//! carries that and the databases left unkeyed beside the keys. It keeps
//! nothing and writes nothing.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;
#[cfg(any(target_os = "windows", test))]
use serde_json::json;
use wxread_crack::Target;
#[cfg(any(target_os = "windows", test))]
use wxread_crack::WechatState;
use wxread_doctor::Listing;
use wxread_sqlcipher::PAGE;

use crate::capture;
use crate::world::World;

/// How long the capture runs, in seconds, when `--seconds` is not given.
pub(crate) const DEFAULT_SECONDS: u64 = 25;
/// The longest a capture may be asked to run.
pub(crate) const MAX_SECONDS: u64 = 600;

/// Captures the keys and answers them as one JSON object, or fails with the
/// one line that says why there are none and how to get them.
pub fn run(data_dir: Option<PathBuf>, seconds: Option<String>) -> anyhow::Result<Value> {
    let seconds = parse_seconds(seconds)?;
    #[cfg(target_os = "windows")]
    let state = {
        let state = WechatState::of_windows(&crate::memory::wechat_window_sizes());
        eprintln!("{}", state.line());
        state
    };

    // Keep every captured key for the one authoritative check at the end, and
    // as each arrives prove it against the databases present then: report the
    // one it opens on stderr the moment it is keyed, so a long capture counts
    // up as it runs. Databases appear while WeChat decrypts them (a fresh
    // login writes them one by one), so the listing is read again per key.
    let mut candidates: Vec<[u8; wxread_crack::KEY_LEN]> = Vec::new();
    let mut reported: BTreeSet<String> = BTreeSet::new();
    let watch = |key: &[u8; wxread_crack::KEY_LEN]| {
        candidates.push(*key);
        let mut keyed = false;
        for db in current_targets(&data_dir) {
            if !reported.contains(&db.path) && wxread_crack::prove(key, &db).is_some() {
                reported.insert(db.path.clone());
                eprintln!("wxread keys: captured {} ({} so far)", db.path, reported.len());
                keyed = true;
            }
        }
        keyed
    };
    if let Err(wxread_crack::Failure(line)) = capture::probe(seconds, watch) {
        return Err(anyhow::anyhow!("{line}"));
    }

    // Prove every captured key against the databases as they stand now: the
    // one answer, and the place a key seen before its database's file existed
    // is still caught.
    let listing = World::from_env(data_dir, None)?.listing();
    match wxread_crack::verify(&candidates, &targets(&listing)) {
        Ok(keys) => {
            #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
            let mut answer = keys.to_value();
            #[cfg(target_os = "windows")]
            note(&mut answer, state, &wxread_doctor::unkeyed(&listing, &keys));
            Ok(answer)
        }
        Err(wxread_crack::Failure(line)) => Err(anyhow::anyhow!("{line}")),
    }
}

/// Notes beside the keys in `answer`, on Windows: the screen WeChat was on
/// as the capture started, and, when databases are left with no key, those
/// databases, also said on stderr with how to key them all.
#[cfg(any(target_os = "windows", test))]
fn note(answer: &mut Value, state: WechatState, unkeyed: &[String]) {
    answer[wxread_keys::WECHAT_STATE] = json!(state.name());
    if !unkeyed.is_empty() {
        eprintln!("{}", wxread_crack::unkeyed_line(unkeyed));
        answer[wxread_keys::UNKEYED] = json!(unkeyed);
    }
}

/// The databases present right now, each with its first page, for proving a
/// key the moment it is captured. Read again on every key because a fresh
/// login writes the databases one at a time; one that cannot be listed or
/// read yet is simply not there yet.
fn current_targets(data_dir: &Option<PathBuf>) -> Vec<Target> {
    match World::from_env(data_dir.clone(), None) {
        Ok(world) => targets(&world.listing()),
        Err(_) => Vec::new(),
    }
}

/// The capture length `--seconds` asks for: a whole number of seconds from 1
/// to [`MAX_SECONDS`], or [`DEFAULT_SECONDS`] when it is not given.
fn parse_seconds(seconds: Option<String>) -> anyhow::Result<u64> {
    let Some(text) = seconds else {
        return Ok(DEFAULT_SECONDS);
    };
    match text.parse::<u64>() {
        Ok(n) if (1..=MAX_SECONDS).contains(&n) => Ok(n),
        _ => Err(anyhow::anyhow!(
            "--seconds must be a whole number of seconds from 1 to {MAX_SECONDS}: pass `--seconds <N>`, or leave it off for {DEFAULT_SECONDS}"
        )),
    }
}

/// Every database under every account, each with its first page, for the
/// captured keys to be matched against. A database shorter than one page, or
/// one that cannot be read, is left out.
fn targets(listing: &Listing) -> Vec<Target> {
    let Listing::Accounts(accounts) = listing else {
        return Vec::new();
    };
    let mut targets = Vec::new();
    for account in accounts {
        let Ok(databases) = &account.databases else {
            continue;
        };
        for path in databases {
            let file = Path::new(&account.db_storage).join(path);
            if let Some(page1) = first_page(&file) {
                targets.push(Target { path: path.clone(), page1 });
            }
        }
    }
    targets
}

/// The first SQLCipher page of a database, or `None` when the file is shorter
/// than one page (so not an encrypted database) or cannot be read.
fn first_page(file: &Path) -> Option<[u8; PAGE]> {
    let mut reader = std::fs::File::open(file).ok()?;
    let mut page = [0u8; PAGE];
    let mut read = 0;
    while read < page.len() {
        match reader.read(&mut page[read..]) {
            Ok(0) => return None,
            Ok(n) => read += n,
            Err(_) => return None,
        }
    }
    Some(page)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wxread_doctor::AccountSeen;
    use wxread_keys::Keys;

    #[test]
    fn only_a_database_of_a_whole_first_page_is_a_target_and_it_carries_that_page() {
        let dir = tempfile::tempdir().unwrap();
        let storage = dir.path().to_str().unwrap().to_string();
        let mut whole = vec![7u8; PAGE];
        whole.extend_from_slice(b"past the first page");
        std::fs::write(dir.path().join("whole.db"), &whole).unwrap();
        std::fs::write(dir.path().join("short.db"), vec![7u8; PAGE - 1]).unwrap();
        let accounts = vec![
            AccountSeen {
                id: "unlisted_1".into(),
                db_storage: storage.clone(),
                databases: Err("macOS refused".into()),
            },
            AccountSeen {
                id: "wxid_a_1".into(),
                db_storage: storage,
                databases: Ok(vec!["whole.db".into(), "short.db".into(), "gone.db".into()]),
            },
        ];
        let found = targets(&Listing::Accounts(accounts));
        assert_eq!(found.iter().map(|t| t.path.as_str()).collect::<Vec<_>>(), ["whole.db"]);
        assert_eq!(found[0].page1, [7u8; PAGE]);
        assert!(targets(&Listing::Missing).is_empty());
    }

    #[test]
    fn the_databases_present_now_are_read_from_the_data_directory_named() {
        let dir = tempfile::tempdir().unwrap();
        let storage = dir.path().join("wxid_a_1").join("db_storage");
        std::fs::create_dir_all(&storage).unwrap();
        std::fs::write(storage.join("m.db"), vec![9u8; PAGE]).unwrap();
        let found = current_targets(&Some(dir.path().to_path_buf()));
        assert_eq!(found.iter().map(|t| t.path.as_str()).collect::<Vec<_>>(), ["m.db"]);
        assert_eq!(found[0].page1, [9u8; PAGE]);
    }

    #[test]
    fn the_answer_carries_the_state_and_the_unkeyed_beside_the_keys_and_reads_back() {
        let keys = Keys::of([("m.db".to_string(), wxread_keys::Key::new([1; 32], Some([2; 16])))]);
        let mut noted = keys.to_value();
        note(&mut noted, WechatState::LoggedIn, &["c.db".to_string()]);
        assert_eq!(noted["wechat_state"], "logged_in");
        assert_eq!(noted["unkeyed"], json!(["c.db"]));
        assert_eq!(noted["m.db"], keys.to_value()["m.db"]);
        assert_eq!(Keys::parse(&noted.to_string()).unwrap(), keys);
        let mut qr = keys.to_value();
        note(&mut qr, WechatState::Qr, &[]);
        assert_eq!(qr["wechat_state"], "qr");
        assert_eq!(qr.get("unkeyed"), None);
    }

    #[test]
    fn seconds_are_a_whole_number_from_one_to_the_most_or_the_default() {
        assert_eq!(parse_seconds(None).unwrap(), DEFAULT_SECONDS);
        assert_eq!(parse_seconds(Some("1".into())).unwrap(), 1);
        assert_eq!(parse_seconds(Some(MAX_SECONDS.to_string())).unwrap(), MAX_SECONDS);
        for wrong in ["0", "601", "2.5", "ten"] {
            let e = parse_seconds(Some(wrong.into())).unwrap_err().to_string();
            assert!(
                e.starts_with("--seconds must be a whole number of seconds from 1 to 600"),
                "{wrong}: {e}"
            );
        }
    }
}
