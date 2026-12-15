//! `wxread watch`: each new message of the account answered once, as one
//! JSON line, read from its message databases' WAL as a test grows it the
//! way WeChat does, with nothing decrypted written.

use std::io::{BufRead as _, BufReader};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use serde_json::{Value, json};
use wxread_schema::{CONTACT_DB, HEAD_IMAGE_DB, SESSION_DB};
use wxread_sqlcipher::PAGE;

use crate::common::{World, snapshot};
use crate::synthetic::{Account, Contact, Live, Said};

const T: i64 = 1_760_000_000;
const GROUP: &str = "123@chatroom";
/// How long a line the watch owes may take: past it, the test fails rather
/// than hangs.
const OWED: Duration = Duration::from_secs(20);
/// How long the watch is given to answer a line it must not.
const QUIET: Duration = Duration::from_millis(1500);

/// A running watch: its process, and the lines it writes as they come.
struct Watch {
    child: Child,
    lines: Receiver<String>,
}

impl Watch {
    /// `wxread watch` with `args` started in `world`, the keys `keys`
    /// supplied.
    fn start(world: &World, keys: &str, args: &[&str]) -> Watch {
        let mut argv = vec!["watch"];
        argv.extend(args);
        let mut command = world.command(&argv);
        command.env("WXREAD_KEYS", keys).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.spawn().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Watch { child, lines }
    }

    /// The next line it writes, one JSON object, within [`OWED`].
    fn next(&self) -> Value {
        match self.lines.recv_timeout(OWED) {
            Ok(line) => serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}")),
            Err(RecvTimeoutError::Timeout) => panic!("no line within {OWED:?}"),
            Err(RecvTimeoutError::Disconnected) => panic!("the watch ended"),
        }
    }

    /// The next `n` lines, each a message's, the message of each.
    fn messages(&self, n: usize) -> Vec<Value> {
        (0..n)
            .map(|_| {
                let line = self.next();
                assert_eq!(line.as_object().unwrap().len(), 1, "{line}");
                line["message"].clone()
            })
            .collect()
    }

    /// That it writes nothing for [`QUIET`].
    fn quiet(&self) {
        match self.lines.recv_timeout(QUIET) {
            Err(RecvTimeoutError::Timeout) => {}
            other => panic!("expected no line, got {other:?}"),
        }
    }

    /// How it exited, within [`OWED`].
    fn exit(&mut self) -> i32 {
        let deadline = std::time::Instant::now() + OWED;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.code().unwrap();
            }
            assert!(std::time::Instant::now() < deadline, "the watch did not exit");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Watch {
    /// It stopped as Ctrl-C stops it, with SIGTERM: how it exited.
    fn stop(&mut self) -> i32 {
        // SAFETY: kill is given the child's own pid.
        unsafe { libc::kill(self.child.id() as i32, libc::SIGTERM) };
        self.exit()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // Stopped, so that a coverage run's watch writes its profile.
        if self.child.try_wait().ok().flatten().is_none() && !std::thread::panicking() {
            self.stop();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// An account with Amy, Bob and their group as contacts and the messages
/// `before` in its message_0, live; the keys of its databases and of
/// `message_1` too, which WeChat makes later.
fn account(world: &World, before: &[Said]) -> (Account, Live, String) {
    let mut account = Account::new(&world.data_dir(), "wxid_me_1a2b");
    account.contacts = vec![
        Contact("wxid_amy", "Amy", ""),
        Contact("wxid_bob", "Bob", "Bobby"),
        Contact(GROUP, "Hiking", ""),
    ];
    account.write();
    let live = Live::new(&account, "message_0", before);
    let keys = account.keys(&[
        CONTACT_DB,
        HEAD_IMAGE_DB,
        SESSION_DB,
        "message/message_0.db",
        "message/message_1.db",
    ]);
    (account, live, keys)
}

fn said(chat: &'static str, n: i64, sender: &'static str) -> Said {
    Said::text(chat, 7000 + n, T + n, sender, &format!("message {n}"))
}

/// The texts of `messages`.
fn texts(messages: &[Value]) -> Vec<&str> {
    messages.iter().map(|m| m["text"]["text"].as_str().unwrap()).collect()
}

/// Every message of `chat` as `wxread messages --oldest-first` answers it.
fn read(world: &World, keys: &str, chat: &str) -> Vec<Value> {
    let answer =
        world.run(&["messages", "--chat", chat, "--oldest-first"], &[("WXREAD_KEYS", keys)]);
    answer.ok()["messages"].as_array().unwrap().clone()
}

/// `message` without the chat the watch names it in.
fn unchatted(message: &Value) -> Value {
    let mut message = message.clone();
    message.as_object_mut().unwrap().remove("chat");
    message
}

#[test]
fn each_message_appended_to_the_wal_is_answered_once_in_order_as_messages_answers_it() {
    let world = World::new();
    let (_account, mut live, keys) = account(&world, &[said("wxid_amy", 1, "wxid_amy")]);
    let watch = Watch::start(&world, &keys, &[]);
    let start = watch.next();
    assert_eq!(
        start,
        json!({"start": {"from": null, "databases": [{"database": "message_0", "newest": "2025-10-09T08:53:21Z"}]}})
    );
    // Said in one commit out of the order they were sent, then two more.
    live.say(&[said("wxid_amy", 3, "wxid_amy"), said("wxid_bob", 2, "wxid_bob")], true);
    let first = watch.messages(2);
    assert_eq!(texts(&first), ["message 2", "message 3"], "oldest first");
    live.say(&[said(GROUP, 4, "wxid_bob")], true);
    live.say(&[said("wxid_amy", 5, "wxid_me_1a2b")], true);
    let later = watch.messages(2);
    assert_eq!(texts(&later), ["message 4", "message 5"]);
    watch.quiet();
    assert_eq!(first[0]["chat"], json!({"id": "wxid_bob", "display_name": "Bobby"}));
    assert_eq!(later[0]["chat"], json!({"id": GROUP, "display_name": "Hiking"}));
    // Each as `wxread messages` answers it.
    let amy = read(&world, &keys, "wxid_amy");
    assert_eq!(unchatted(&first[1]), amy[1]);
    assert_eq!(unchatted(&later[1]), amy[2]);
    assert_eq!(unchatted(&first[0]), read(&world, &keys, "wxid_bob")[0]);
    assert_eq!(unchatted(&later[0]), read(&world, &keys, GROUP)[0]);
    let mut watch = watch;
    assert_eq!(watch.stop(), 0, "stopped is never failed");
}

#[test]
fn from_answers_what_was_sent_since_first() {
    let world = World::new();
    let before = [
        said("wxid_amy", 1, "wxid_amy"),
        said("wxid_bob", 3, "wxid_bob"),
        said("wxid_amy", 2, "wxid_amy"),
    ];
    let (account, mut live, keys) = account(&world, &before);
    let _second = Live::new(&account, "message_1", &[said("wxid_bob", 4, "wxid_bob")]);
    let watch = Watch::start(&world, &keys, &["--from", "2025-10-09T08:53:22Z"]);
    assert_eq!(
        watch.next()["start"],
        json!({"from": "2025-10-09T08:53:22Z", "databases": [
            {"database": "message_0", "newest": "2025-10-09T08:53:23Z"},
            {"database": "message_1", "newest": "2025-10-09T08:53:24Z"},
        ]}),
        "each message database is held beside the others"
    );
    assert_eq!(texts(&watch.messages(3)), ["message 2", "message 3", "message 4"]);
    live.say(&[said("wxid_amy", 5, "wxid_amy")], true);
    assert_eq!(texts(&watch.messages(1)), ["message 5"]);
}

#[test]
fn a_checkpoint_between_two_messages_skips_none_and_answers_none_twice() {
    let world = World::new();
    let (_account, mut live, keys) = account(&world, &[]);
    let watch = Watch::start(&world, &keys, &[]);
    assert_eq!(watch.next()["start"]["databases"][0]["newest"], Value::Null);
    live.say(&[said("wxid_amy", 1, "wxid_amy")], true);
    assert_eq!(texts(&watch.messages(1)), ["message 1"]);
    live.checkpoint();
    live.say(&[said("wxid_amy", 2, "wxid_amy")], true);
    assert_eq!(texts(&watch.messages(1)), ["message 2"]);
    live.checkpoint();
    watch.quiet();
    live.say(&[said("wxid_bob", 3, "wxid_bob")], true);
    assert_eq!(texts(&watch.messages(1)), ["message 3"]);
    watch.quiet();
}

#[test]
fn a_message_database_that_appears_is_read() {
    let world = World::new();
    let (account, mut live, keys) = account(&world, &[said("wxid_amy", 1, "wxid_amy")]);
    let watch = Watch::start(&world, &keys, &[]);
    watch.next();
    // Made, but not yet holding a page: read once it does.
    let later = account.storage.join("message/message_1.db");
    std::fs::write(&later, b"").unwrap();
    watch.quiet();
    let mut later = Live::new(&account, "message_1", &[said("wxid_bob", 2, "wxid_bob")]);
    assert_eq!(texts(&watch.messages(1)), ["message 2"]);
    later.say(&[said("wxid_bob", 3, "wxid_bob")], true);
    live.say(&[said("wxid_amy", 4, "wxid_amy")], true);
    assert_eq!(texts(&watch.messages(2)), ["message 3", "message 4"]);
}

#[test]
fn a_message_database_of_one_page_is_read_with_its_wal() {
    let world = World::new();
    let (account, _live, keys) = account(&world, &[]);
    let watch = Watch::start(&world, &keys, &[]);
    watch.next();
    // Made elsewhere under the same keys, then laid down as WeChat has one
    // before its first checkpoint: one page in the file, all in the WAL.
    let elsewhere = World::new();
    let made = Account::new(&elsewhere.data_dir(), account.id);
    Live::new(&made, "message_1", &[said("wxid_bob", 2, "wxid_bob")]);
    let whole = std::fs::read(made.storage.join("message/message_1.db")).unwrap();
    let pages: Vec<&[u8; PAGE]> = whole.chunks(PAGE).map(|p| p.try_into().unwrap()).collect();
    let size = pages.len() as u32;
    let frames: Vec<_> =
        (1..=size).zip(&pages).map(|(n, p)| (n, if n == size { size } else { 0 }, *p)).collect();
    let file = account.storage.join("message/message_1.db");
    std::fs::write(format!("{}-wal", file.display()), wxread_sqlcipher::wal(&frames, (5, 6)))
        .unwrap();
    std::fs::write(&file, pages[0]).unwrap();
    assert_eq!(texts(&watch.messages(1)), ["message 2"]);
}

#[test]
fn a_frame_not_yet_ending_a_commit_waits_for_it() {
    let world = World::new();
    let (_account, mut live, keys) = account(&world, &[]);
    let watch = Watch::start(&world, &keys, &[]);
    watch.next();
    live.say(&[said("wxid_amy", 1, "wxid_amy")], false);
    watch.quiet();
    live.commit();
    assert_eq!(texts(&watch.messages(1)), ["message 1"]);
}

/// A database is large and its WAL small: once a WAL is begun, a commit is
/// read from it alone, so it is answered though the database can no longer
/// be read.
#[test]
fn a_commit_is_read_from_the_wal_without_reading_the_database_again() {
    use std::os::unix::fs::PermissionsExt as _;
    let world = World::new();
    let (account, mut live, keys) = account(&world, &[]);
    let watch = Watch::start(&world, &keys, &[]);
    watch.next();
    live.say(&[said("wxid_amy", 1, "wxid_amy")], true);
    assert_eq!(texts(&watch.messages(1)), ["message 1"]);
    let file = account.storage.join("message/message_0.db");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    live.say(&[said("wxid_amy", 2, "wxid_amy")], true);
    assert_eq!(texts(&watch.messages(1)), ["message 2"]);
}

#[test]
fn a_key_that_stops_opening_its_database_ends_the_watch_naming_the_fix() {
    let world = World::new();
    let (_account, mut live, keys) = account(&world, &[]);
    let mut watch = Watch::start(&world, &keys, &[]);
    watch.next();
    live.rekey();
    let line = watch.next();
    let error = line["error"].as_str().unwrap_or_else(|| panic!("{line}"));
    assert_eq!(line.as_object().unwrap().len(), 1, "{line}");
    assert!(
        error.contains("message/message_0.db") && error.contains("sudo wxread keys"),
        "{error}"
    );
    assert_eq!(watch.exit(), 1);
    assert!(watch.lines.recv_timeout(QUIET).is_err(), "nothing after the failure");
}

#[test]
fn a_db_storage_that_cannot_be_listed_ends_the_watch_naming_the_fix() {
    use std::os::unix::fs::PermissionsExt as _;
    let world = World::new();
    let (account, _live, keys) = account(&world, &[]);
    let mut watch = Watch::start(&world, &keys, &[]);
    watch.next();
    let dir = account.storage.join("message");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    let line = watch.next();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let error = line["error"].as_str().unwrap_or_else(|| panic!("{line}"));
    assert_eq!(line.as_object().unwrap().len(), 1, "{line}");
    assert!(error.contains("cannot be listed") && error.contains("wxread doctor"), "{error}");
    assert_eq!(watch.exit(), 1);
    assert!(watch.lines.recv_timeout(QUIET).is_err(), "nothing after the failure");
}

#[test]
fn it_changes_no_file_but_wechats_and_writes_nothing_decrypted() {
    let world = World::new();
    let (account, mut live, keys) = account(&world, &[said("wxid_amy", 1, "wxid_amy")]);
    let watch = Watch::start(&world, &keys, &["--from", "2025-10-09"]);
    watch.next();
    watch.messages(1);
    let wechats = snapshot(&world.root);
    live.say(&[said("wxid_amy", 2, "wxid_amy")], true);
    watch.messages(1);
    live.checkpoint();
    live.say(&[said("wxid_amy", 3, "wxid_amy")], true);
    watch.messages(1);
    let after = snapshot(&world.root);
    let db = account.storage.join("message/message_0.db");
    // WeChat's own: the database, its WAL, and the directory it is moved
    // into on a checkpoint.
    let written: Vec<PathBuf> = vec![
        db.clone(),
        PathBuf::from(format!("{}-wal", db.display())),
        db.parent().unwrap().to_path_buf(),
    ];
    for (path, was) in &wechats {
        if !written.contains(path) {
            assert_eq!(after.get(path), Some(was), "{} changed", path.display());
        }
    }
    let added: Vec<&PathBuf> =
        after.keys().filter(|p| !wechats.contains_key(*p) && !written.contains(p)).collect();
    assert!(added.is_empty(), "{added:?}");
    for (path, (bytes, _)) in &after {
        let plain = bytes.windows(15).any(|w| w == b"SQLite format 3");
        assert!(!plain, "{} holds a decrypted database", path.display());
    }
}

#[test]
fn a_new_database_the_keys_do_not_open_ends_the_watch_naming_the_fix() {
    let world = World::new();
    let (account, _live, _) = account(&world, &[]);
    let keys = account.keys(&[CONTACT_DB, HEAD_IMAGE_DB, SESSION_DB, "message/message_0.db"]);
    let mut watch = Watch::start(&world, &keys, &[]);
    watch.next();
    let _later = Live::new(&account, "message_1", &[said("wxid_bob", 2, "wxid_bob")]);
    let line = watch.next();
    let error = line["error"].as_str().unwrap_or_else(|| panic!("{line}"));
    assert_eq!(line.as_object().unwrap().len(), 1, "{line}");
    assert!(
        error.contains("message/message_1.db") && error.contains("sudo wxread keys"),
        "{error}"
    );
    assert_eq!(watch.exit(), 1);
    assert!(watch.lines.recv_timeout(QUIET).is_err(), "nothing after the failure");
}
