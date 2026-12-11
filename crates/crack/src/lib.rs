//! Proving which captured key opens which database
//! (docs/adr/0005-keys-from-the-crypto-call.md).
//!
//! WeChat for Mac 4.x keeps no database key resident where a memory scan can
//! read it: the raw 32-byte key appears only for the instant it is handed to
//! CommonCrypto to decrypt a page. The effect crate captures those keys with
//! Frida (one 32-byte candidate per distinct AES-256 key seen) and reads the
//! first page of each database; everything here is a pure function over those
//! bytes:
//!
//! - [`prove`] is that check for one captured key against one database: the
//!   [`Key`] it yields when it opens the database's first page, or nothing.
//! - [`verify`] keeps only the captured keys that open a database — each
//!   proved by [`prove`], over [`wxread_sqlcipher::opens`], the same check
//!   every reader makes before a page is decrypted — and answers them as the
//!   keys, or the one line saying none was captured. A caller that wants to
//!   report each database the moment its key is seen calls [`prove`] per
//!   captured key instead, and [`verify`] over everything at the end stays the
//!   one authoritative answer.
//! - The other failures a capture can end in (not root, no WeChat, the tool
//!   missing, Frida refused or failed) each have one line here, carrying the
//!   command that fixes them; the effect crate picks the one that happened.

use wxread_keys::{Key, Keys};
use wxread_sqlcipher::PAGE;

/// How many bytes a database key is.
pub const KEY_LEN: usize = 32;
/// How many bytes of a first page are its salt.
const SALT_LEN: usize = 16;

/// One database to find the key of: its path under `db_storage`, as the keys
/// are answered, and its first page.
#[derive(Debug, Clone)]
pub struct Target {
    pub path: String,
    pub page1: [u8; PAGE],
}

/// Why `keys` cannot answer: the one line it prints, carrying its own fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure(pub String);

/// `keys` was not run as root, and only root may attach Frida to WeChat.
///
/// macOS attaches Frida through the kernel's task port, which only root holds;
/// Windows attaches as the user who owns the target process, so there the same
/// name carries the "run as WeChat's own user" sense and no elevation is asked.
#[cfg(not(target_os = "windows"))]
pub const NOT_ROOT: &str = "wxread keys captures the keys from the running WeChat with Frida, which only root may attach to: run `sudo wxread keys`";
#[cfg(target_os = "windows")]
pub const NOT_ROOT: &str = "wxread keys captures the keys from the running WeChat with Frida: run it as the same Windows user WeChat is running as, with no elevation needed";
/// No WeChat process was found to capture from.
#[cfg(not(target_os = "windows"))]
pub const NOT_RUNNING: &str = "WeChat is not running, so there is nothing to capture keys from: open the re-signed WeChat copy and log in (`wxread keys --help` says how), then run `sudo wxread keys`";
#[cfg(target_os = "windows")]
pub const NOT_RUNNING: &str = "WeChat is not running, so there is nothing to capture keys from: open WeChat and log in, then run `wxread keys`";
/// WeChat was attached and hooked, but it decrypted no page while the capture
/// ran, so no key was seen.
#[cfg(not(target_os = "windows"))]
pub const NOTHING_CAPTURED: &str = "WeChat is running but no database key was captured: while `sudo wxread keys` runs, open chats, use search and open files in WeChat so it decrypts its databases; then run `sudo wxread keys` again";
#[cfg(target_os = "windows")]
pub const NOTHING_CAPTURED: &str = "WeChat is running but no database key was captured: while `wxread keys` runs, open chats, use search and open files in WeChat so it decrypts its databases; then run `wxread keys` again";

/// The capture tool `name` (uv, which runs Frida) is not installed; `install`
/// is the command that installs it.
#[cfg(not(target_os = "windows"))]
pub fn tool_missing(name: &str, install: &str) -> Failure {
    Failure(format!(
        "wxread keys runs Frida through {name}, and {name} is not installed: install it (`{install}`), then run `sudo wxread keys`"
    ))
}
#[cfg(target_os = "windows")]
pub fn tool_missing(name: &str, install: &str) -> Failure {
    Failure(format!(
        "wxread keys runs Frida through {name}, and {name} is not installed: install it (`{install}`), then run `wxread keys`"
    ))
}

/// Frida could not attach to WeChat, for `cause`. On macOS this is almost
/// always a signed build without `get-task-allow`, so the fix is to capture
/// from a re-signed copy; on Windows attach is to the user's own process and
/// needs no re-signing, so the fix is simply to run as WeChat's own user.
#[cfg(not(target_os = "windows"))]
pub fn attach_refused(cause: &str) -> Failure {
    Failure(format!(
        "Frida could not attach to WeChat ({cause}): it is a signed build without get-task-allow, so capture from a re-signed copy — clone WeChat.app, `wxread resign --app <copy> --yes`, open the copy and log in, then `sudo wxread keys` (`wxread keys --help` has the steps)"
    ))
}
#[cfg(target_os = "windows")]
pub fn attach_refused(cause: &str) -> Failure {
    Failure(format!(
        "Frida could not attach to WeChat ({cause}): run `wxread keys` as the same Windows user WeChat is running as, with WeChat open and logged in"
    ))
}

/// Frida or uv ran but ended in an error that is not a refused attach.
#[cfg(not(target_os = "windows"))]
pub fn capture_failed(why: &str) -> Failure {
    Failure(format!(
        "Frida could not capture WeChat's keys ({why}): `wxread keys --help` says what the capture needs, then run `sudo wxread keys` again"
    ))
}
#[cfg(target_os = "windows")]
pub fn capture_failed(why: &str) -> Failure {
    Failure(format!(
        "Frida could not capture WeChat's keys ({why}): `wxread keys --help` says what the capture needs, then run `wxread keys` again"
    ))
}

/// The captured keys that open a database, each proved against its first page
/// by [`wxread_sqlcipher::opens`]; or [`NOTHING_CAPTURED`] when none does. A
/// database no captured key opens is simply absent from the answer, never
/// guessed.
pub fn verify(candidates: &[[u8; KEY_LEN]], dbs: &[Target]) -> Result<Keys, Failure> {
    let mut found: Vec<(String, Key)> = Vec::new();
    for db in dbs {
        for candidate in candidates {
            if let Some(key) = prove(candidate, db) {
                found.push((db.path.clone(), key));
                break;
            }
        }
    }
    if found.is_empty() {
        return Err(Failure(NOTHING_CAPTURED.to_string()));
    }
    Ok(Keys::of(found))
}

/// The [`Key`] a captured `candidate` yields for one database — its 32 bytes
/// with the salt taken from the database's first page — when the candidate
/// opens that page by [`wxread_sqlcipher::opens`]; or `None` when it does not.
/// This is the one check [`verify`] makes per candidate, exposed so a caller
/// can prove keys one at a time as they are captured and report each database
/// as it is keyed.
pub fn prove(candidate: &[u8; KEY_LEN], db: &Target) -> Option<Key> {
    if wxread_sqlcipher::opens(&Key::new(*candidate, None), &db.page1) {
        Some(Key::new(*candidate, Some(salt_of(&db.page1))))
    } else {
        None
    }
}

/// Which screen WeChat for Windows is on as a capture starts, read from the
/// size of its main window: the QR login screen, where a login is still to
/// come and will decrypt every database; logged in, where only what WeChat
/// decrypts while the capture runs is keyed; or a window this build does not
/// know, never guessed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WechatState {
    Qr,
    LoggedIn,
    Unknown,
}

/// The QR login screen's window, in logical pixels (the size a process that
/// is not DPI-aware is told): fixed, 293×387 in WeChat 4.x on Windows 11,
/// measured at 4K and 200%.
pub const QR_WINDOW: (u32, u32) = (293, 387);
/// How far, in logical pixels, a window may be from [`QR_WINDOW`] on either
/// side and still be the QR screen: room for rounding at other scales.
pub const QR_SLACK: u32 = 12;
/// The smallest main window a logged-in WeChat is taken to have: 883×642
/// when measured, and the user may make it larger, never this small.
pub const LOGGED_IN_MIN: (u32, u32) = (600, 450);

impl WechatState {
    /// The state as `keys` answers it in `wechat_state`.
    pub fn name(self) -> &'static str {
        match self {
            WechatState::Qr => "qr",
            WechatState::LoggedIn => "logged_in",
            WechatState::Unknown => "unknown",
        }
    }

    /// The state of one main window `width`×`height` in logical pixels.
    pub fn of_window(width: u32, height: u32) -> WechatState {
        if width.abs_diff(QR_WINDOW.0) <= QR_SLACK && height.abs_diff(QR_WINDOW.1) <= QR_SLACK {
            WechatState::Qr
        } else if width >= LOGGED_IN_MIN.0 && height >= LOGGED_IN_MIN.1 {
            WechatState::LoggedIn
        } else {
            WechatState::Unknown
        }
    }

    /// The state WeChat's main windows say together: the one they all
    /// say, or [`WechatState::Unknown`] when there is none or they differ.
    pub fn of_windows(sizes: &[(u32, u32)]) -> WechatState {
        let mut state: Option<WechatState> = None;
        for &(width, height) in sizes {
            let one = WechatState::of_window(width, height);
            match state {
                None => state = Some(one),
                Some(seen) if seen != one => return WechatState::Unknown,
                Some(_) => {}
            }
        }
        state.unwrap_or(WechatState::Unknown)
    }

    /// The line `keys` says on stderr as it starts, naming the state and
    /// what follows from it for this capture.
    pub fn line(self) -> &'static str {
        match self {
            WechatState::Qr => {
                "wxread keys: WeChat is at the QR screen: scan the code and log in while this runs, and the login keys every database"
            }
            WechatState::LoggedIn => {
                "wxread keys: WeChat is logged in: only the databases it decrypts while this runs are keyed; the whole set comes from a capture started at the QR screen before logging in (log out, do not quit WeChat, run `wxread keys --seconds 300`, then log in)"
            }
            WechatState::Unknown => {
                "wxread keys: WeChat's screen is unknown (its main window is neither the QR screen nor a logged-in window this build knows): the whole set of keys comes from a capture started at the QR screen before logging in"
            }
        }
    }
}

/// The line `keys` says on stderr when it ends with databases still
/// unkeyed: which, and that a capture started at the QR screen keys them.
/// `None` when every database is keyed.
pub fn unkeyed_line(unkeyed: &[String]) -> Option<String> {
    if unkeyed.is_empty() {
        return None;
    }
    Some(format!(
        "wxread keys: {} databases have no key yet: {}. To key them all, log out of WeChat to the QR screen (log out, do not quit WeChat), run `wxread keys --seconds 300`, and log in while it runs",
        unkeyed.len(),
        unkeyed.join(", ")
    ))
}

/// The salt a first page starts with: its first 16 bytes.
fn salt_of(page1: &[u8; PAGE]) -> [u8; SALT_LEN] {
    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&page1[..SALT_LEN]);
    salt
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const KEY: [u8; 32] = [
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff, 0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
        0xee, 0xff,
    ];
    const SALT: [u8; 16] = [
        0xde, 0xad, 0xbe, 0xef, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b,
        0x0c,
    ];

    /// A synthetic first page that `key` and `salt` open, built the way
    /// `wxread_sqlcipher::opens` checks: a correct candidate opens it. No real
    /// database or key.
    fn page(key: &[u8; 32], salt: &[u8; 16], body: &[u8]) -> [u8; PAGE] {
        let mut plain = [0u8; PAGE];
        let take = body.len().min(PAGE);
        plain[..take].copy_from_slice(&body[..take]);
        let db = wxread_sqlcipher::encrypt(&plain, key, salt, |n| [n as u8 ^ 0x5a; 16]);
        let mut first = [0u8; PAGE];
        first.copy_from_slice(&db[..PAGE]);
        first
    }

    #[test]
    fn verify_finds_the_key_of_each_database_among_the_captured() {
        let other = [9u8; 32];
        let dbs = [Target {
            path: "message/message_0.db".to_string(),
            page1: page(&KEY, &SALT, b"chat"),
        }];
        // The capture order is whatever CommonCrypto was called in; the wrong
        // key before the right one changes nothing.
        let keys = verify(&[other, KEY], &dbs).unwrap();
        let value = keys.to_value();
        assert_eq!(value["message/message_0.db"]["enc_key"], wxread_keys::encode(&KEY));
        assert_eq!(value["message/message_0.db"]["salt"], wxread_keys::encode(&SALT));
    }

    #[test]
    fn prove_yields_the_key_with_its_salt_for_the_database_it_opens_and_nothing_else() {
        let db =
            Target { path: "message/message_0.db".to_string(), page1: page(&KEY, &SALT, b"chat") };
        let key = prove(&KEY, &db).expect("the key that built the page opens it");
        let value = wxread_keys::Keys::of(vec![(db.path.clone(), key)]).to_value();
        assert_eq!(value[&db.path]["enc_key"], wxread_keys::encode(&KEY));
        assert_eq!(value[&db.path]["salt"], wxread_keys::encode(&SALT));
        // A key that does not open the page yields nothing.
        assert!(prove(&[9u8; 32], &db).is_none());
    }

    #[test]
    fn nothing_captured_when_no_key_opens_a_database() {
        let dbs = [Target { path: "m.db".to_string(), page1: page(&KEY, &SALT, b"chat") }];
        // Captured something, but none of it opens the database.
        let Failure(line) = verify(&[[9u8; 32]], &dbs).unwrap_err();
        assert!(line.contains("no database key was captured"), "{line}");
        // Captured nothing at all is the same answer.
        assert_eq!(verify(&[], &dbs).unwrap_err(), verify(&[[9u8; 32]], &dbs).unwrap_err());
    }

    #[test]
    fn every_failure_line_names_the_command_that_fixes_it() {
        let lines = [
            Failure(NOT_ROOT.to_string()),
            Failure(NOT_RUNNING.to_string()),
            Failure(NOTHING_CAPTURED.to_string()),
            tool_missing("uv", "brew install uv"),
            attach_refused("os error 5"),
            capture_failed("uv exited with code 1"),
        ];
        for Failure(line) in lines {
            assert!(line.contains("wxread") || line.contains("brew install"), "{line}");
        }
    }

    #[test]
    fn the_qr_screen_is_told_by_its_window_and_rounding_at_other_scales_is_allowed() {
        assert_eq!(WechatState::of_window(293, 387), WechatState::Qr);
        assert_eq!(WechatState::of_window(293 + QR_SLACK, 387 - QR_SLACK), WechatState::Qr);
        assert_eq!(WechatState::of_window(293 + QR_SLACK + 1, 387), WechatState::Unknown);
    }

    #[test]
    fn a_logged_in_window_is_one_at_least_its_smallest_size() {
        assert_eq!(WechatState::of_window(883, 642), WechatState::LoggedIn);
        assert_eq!(WechatState::of_window(1920, 1040), WechatState::LoggedIn);
        assert_eq!(WechatState::of_window(600, 450), WechatState::LoggedIn);
        assert_eq!(WechatState::of_window(599, 642), WechatState::Unknown);
        assert_eq!(WechatState::of_window(883, 449), WechatState::Unknown);
    }

    #[test]
    fn a_window_that_fits_neither_or_windows_that_disagree_are_unknown() {
        assert_eq!(WechatState::of_window(0, 0), WechatState::Unknown);
        assert_eq!(WechatState::of_window(400, 300), WechatState::Unknown);
        assert_eq!(WechatState::of_windows(&[]), WechatState::Unknown);
        assert_eq!(WechatState::of_windows(&[(883, 642), (1000, 700)]), WechatState::LoggedIn);
        assert_eq!(WechatState::of_windows(&[(293, 387)]), WechatState::Qr);
        assert_eq!(WechatState::of_windows(&[(293, 387), (883, 642)]), WechatState::Unknown);
    }

    #[test]
    fn each_state_has_its_name_and_its_line() {
        assert_eq!(WechatState::Qr.name(), "qr");
        assert_eq!(WechatState::LoggedIn.name(), "logged_in");
        assert_eq!(WechatState::Unknown.name(), "unknown");
        assert!(WechatState::Qr.line().contains("QR screen"));
        let logged_in = WechatState::LoggedIn.line();
        assert!(logged_in.contains("logged in") && logged_in.contains("before logging in"));
        assert!(WechatState::Unknown.line().contains("unknown"));
    }

    #[test]
    fn the_unkeyed_line_names_them_and_says_to_log_out_not_quit() {
        assert_eq!(unkeyed_line(&[]), None);
        let line = unkeyed_line(&["a.db".to_string(), "b.db".to_string()]).unwrap();
        assert!(line.contains("2 databases have no key yet: a.db, b.db"), "{line}");
        assert!(line.contains("log out") && line.contains("do not quit WeChat"), "{line}");
    }

    proptest! {
        // Over random keys, salts and bodies, the key that built a page is the
        // one `verify` reports for it, and a different key is not.
        #[test]
        fn verify_reports_only_the_key_that_built_the_page(
            key: [u8; 32], salt: [u8; 16], body in proptest::collection::vec(any::<u8>(), 0..200),
        ) {
            prop_assume!(key != [0u8; 32]);
            let dbs = [Target { path: "m.db".to_string(), page1: page(&key, &salt, &body) }];
            let value = verify(&[key], &dbs).unwrap().to_value();
            prop_assert_eq!(value["m.db"]["enc_key"].as_str().unwrap(), wxread_keys::encode(&key));

            let mut other = key;
            other[(key[0] as usize) % 32] ^= 1;
            prop_assert!(verify(&[other], &dbs).is_err());
        }
    }
}
