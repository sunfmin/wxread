//! What `wxread file get` and `wxread avatar` make of the media WeChat
//! for Mac 4.x keeps: where each kind's file lies under the account's
//! directory (the one above `db_storage`), how an image is decrypted
//! ([`image`]), what a file's first bytes say it is, and what an agent is
//! told when WeChat does not hold one. The effect crate reads the files
//! and writes the one asked for; nothing here does. Where each kind lies,
//! as bizkernel's wechat-intake found it:
//!
//! - an image: `msg/attach/<md5 of the chat>/<YYYY-MM>/Img/<name>.dat`
//!   (`<name>_h.dat` the full one when there is one, `<name>_t.dat` its
//!   thumbnail), sealed ([`image`]);
//! - a video: `msg/video/<YYYY-MM>/<name>.mp4`, its thumbnail
//!   `<name>_thumb.jpg`;
//! - a file: `msg/file/<YYYY-MM>/<name>`, the one of its size when several
//!   share its name; else a copy WeChat renamed `<stem>(<n>)<.ext>` when a
//!   file of its name was there, the one of its size and MD5 ([`Media::copy`]);
//! - a voice message: its SILK or Opus bytes in `message/media_<n>.db`'s
//!   `VoiceInfo`, by the message's server id;
//! - a sticker: on WeChat's CDN, at its address, checked against its MD5;
//! - an item of a note sent into a chat: under the note's own directory,
//!   `msg/attach/<md5 of the chat>/<YYYY-MM>/Rec/<dir>`, `<dir>` in the
//!   message's `packed_info_data` (field 9, its field 1), by its place in
//!   the note: an image `Img/<place>` (sealed), its thumbnail
//!   `Img/<place>_t`; a file `F/<place>/<its name>`, the note's own body
//!   `Dat/<place>/<its name, else its place>`, neither sealed. Found on
//!   WeChat for Mac 4.1, every file of the 21 notes of one account named so;
//! - a Moment's image: `cache/<YYYY-MM>/Sns/Img/<k[..2]>/<k[2..]>`, no
//!   extension, sealed ([`image`]), `k` the MD5 in lowercase hex of
//!   `<post id>_<media id>_<n>`, `n` [`MOMENT_IMAGE`] (its thumbnail one
//!   of [`MOMENT_IMAGE_THUMBNAILS`], the smaller copies),
//!   the ids as `sns/sns.db`'s XML says them (the post's `<id>`, which is
//!   the row's `tid` read unsigned; the media's `<id>`) and the month the
//!   one it was posted in; a Moment's video is
//!   `cache/<YYYY-MM>/Sns/Video/<k[..2]>/<k[2..]>.mp4` by [`MOMENT_VIDEO`], its
//!   thumbnail the `.jpg` beside it. Found on WeChat for Mac 4.1.5, as
//!   docs/moment-cache.md records with the script that counts it again.

pub mod image;

/// The option that names where the file is written, and the one that asks
/// for the thumbnail.
pub const OUT_FLAG: &str = "--out";
pub const THUMBNAIL_FLAG: &str = "--thumbnail";

/// The copies WeChat caches of a Moment's media, each by the number that
/// ends the name it is cached under (`<post id>_<media id>_<n>`): an
/// image's own, its smaller ones in the order taken for its thumbnail, and
/// a video's (its thumbnail the `.jpg` beside it).
pub const MOMENT_IMAGE: u8 = 2;
pub const MOMENT_IMAGE_THUMBNAILS: [u8; 2] = [1, 6];
pub const MOMENT_VIDEO: u8 = 3;

/// A media message's file: what finds it, each part None when the message
/// does not say it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Media {
    Image {
        name: Option<String>,
    },
    Video {
        name: Option<String>,
    },
    /// `name` the one it is stored as, `size` its bytes and `md5` theirs
    /// when the message says.
    File {
        name: Option<String>,
        size: Option<u64>,
        md5: Option<String>,
    },
    Sticker {
        md5: Option<String>,
        url: Option<String>,
    },
    Voice,
    /// An image of a note sent into a chat, by the note's directory
    /// (`Rec/<rec>`) and the image's place in the note.
    NoteImage {
        rec: Option<String>,
        place: usize,
    },
    /// A file of a note sent into a chat, the note's own body among them,
    /// by the note's directory, the file's place in the note and its name.
    NoteFile {
        rec: Option<String>,
        place: usize,
        name: Option<String>,
    },
    /// A Moment's image, by the ids of its post and of its media, as
    /// `sns/sns.db` says them.
    MomentImage {
        post: u64,
        media: u64,
    },
    /// A Moment's video, by the ids of its post and of its media, as
    /// `sns/sns.db` says them.
    MomentVideo {
        post: u64,
        media: u64,
    },
}

impl Media {
    /// Its kind, as `wxread messages` names it.
    pub fn kind(&self) -> &'static str {
        match self {
            Media::Image { .. } | Media::NoteImage { .. } | Media::MomentImage { .. } => "image",
            Media::Video { .. } | Media::MomentVideo { .. } => "video",
            Media::File { .. } | Media::NoteFile { .. } => "file",
            Media::Sticker { .. } => "sticker",
            Media::Voice => "voice",
        }
    }

    /// Whether WeChat keeps a thumbnail of its kind: an image's and a
    /// video's, a message's, a note's or a Moment's.
    pub fn has_thumbnail(&self) -> bool {
        matches!(
            self,
            Media::Image { .. }
                | Media::NoteImage { .. }
                | Media::Video { .. }
                | Media::MomentImage { .. }
                | Media::MomentVideo { .. }
        )
    }

    /// The directory under the account's whose months (`YYYY-MM`) hold its
    /// file, for a message of the chat whose [`chat_dir`] is `chat_dir`
    /// (a Moment's has none): None for a voice message and a sticker,
    /// which are not kept in one.
    pub fn shelf(&self, chat_dir: &str) -> Option<String> {
        match self {
            Media::Image { .. } | Media::NoteImage { .. } | Media::NoteFile { .. } => {
                Some(format!("msg/attach/{chat_dir}"))
            }
            Media::Video { .. } => Some("msg/video".into()),
            Media::File { .. } => Some("msg/file".into()),
            Media::MomentImage { .. } | Media::MomentVideo { .. } => Some("cache".into()),
            Media::Sticker { .. } | Media::Voice => None,
        }
    }

    /// The paths in a month of its shelf that are its file, or with
    /// `thumbnail` its thumbnail, the one to take first first: none when
    /// the message names none.
    pub fn names(&self, thumbnail: bool) -> Vec<String> {
        match (self, thumbnail) {
            (Media::Image { name: Some(n) }, false) => {
                vec![format!("Img/{n}_h.dat"), format!("Img/{n}.dat")]
            }
            (Media::Image { name: Some(n) }, true) => vec![format!("Img/{n}_t.dat")],
            (Media::Video { name: Some(n) }, false) => vec![format!("{n}.mp4")],
            (Media::Video { name: Some(n) }, true) => vec![format!("{n}_thumb.jpg")],
            (Media::File { name: Some(n), .. }, false) if is_one_name(n) => vec![n.clone()],
            (Media::NoteImage { rec: Some(r), place }, thumbnail) if is_one_name(r) => {
                let t = if thumbnail { "_t" } else { "" };
                vec![format!("Rec/{r}/Img/{place}{t}")]
            }
            (Media::NoteFile { rec: Some(r), place, name }, false) if is_one_name(r) => {
                let n = name.clone().unwrap_or_else(|| place.to_string());
                if !is_one_name(&n) {
                    return Vec::new();
                }
                vec![format!("Rec/{r}/F/{place}/{n}"), format!("Rec/{r}/Dat/{place}/{n}")]
            }
            (Media::MomentImage { post, media }, false) => {
                vec![moment("Img", *post, *media, MOMENT_IMAGE, "")]
            }
            (Media::MomentImage { post, media }, true) => MOMENT_IMAGE_THUMBNAILS
                .iter()
                .map(|&n| moment("Img", *post, *media, n, ""))
                .collect(),
            (Media::MomentVideo { post, media }, false) => {
                vec![moment("Video", *post, *media, MOMENT_VIDEO, ".mp4")]
            }
            (Media::MomentVideo { post, media }, true) => {
                vec![moment("Video", *post, *media, MOMENT_VIDEO, ".jpg")]
            }
            _ => Vec::new(),
        }
    }

    /// Whether the bytes found, its file's or its thumbnail's, are sealed
    /// as an image is ([`image`]), so are decrypted before they are
    /// written.
    pub fn sealed(&self) -> bool {
        matches!(self, Media::Image { .. } | Media::NoteImage { .. } | Media::MomentImage { .. })
    }

    /// Whether `entry`, a name in a month of its shelf, is a copy WeChat
    /// made of its file under a name of its own: `<stem>(<n>)<.ext>`, `n` a
    /// positive number, when its name is `<stem><.ext>` (`report (1).docx`
    /// copied as `report (1)(1).docx`), as WeChat for Mac 4.x names a file
    /// it downloads beside one of its name. Only a file's are.
    pub fn copy(&self, entry: &str) -> bool {
        let Media::File { name: Some(name), .. } = self else {
            return false;
        };
        if !is_one_name(name) {
            return false;
        }
        let (stem, ext) = match name.rfind('.') {
            Some(dot) if dot > 0 => name.split_at(dot),
            _ => (name.as_str(), ""),
        };
        let Some(n) = entry.strip_prefix(stem).and_then(|rest| rest.strip_suffix(ext)) else {
            return false;
        };
        let Some(n) = n.strip_prefix('(').and_then(|n| n.strip_suffix(')')) else {
            return false;
        };
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && n.bytes().any(|b| b != b'0')
    }

    /// Of the files found under its names, each with its size, and of the
    /// copies WeChat renamed ([`Media::copy`]), each with its size, the
    /// one to take, `bytes_of` reading one's bytes: a file's of the
    /// size the message says; else a copy of that size whose MD5 is the one
    /// the message says, or the only copy of that size when it says none,
    /// so a copy of another file is never taken; else the first found.
    pub fn pick<'a, P>(
        &self,
        found: &'a [(P, u64)],
        copies: &'a [(P, u64)],
        bytes_of: impl Fn(&P) -> Option<Vec<u8>>,
    ) -> Option<&'a P> {
        let (size, md5) = match self {
            Media::File { size, md5, .. } => (*size, md5.as_deref()),
            _ => (None, None),
        };
        for (p, s) in found {
            if size == Some(*s) {
                return Some(p);
            }
        }
        let mut copy = None;
        for (p, s) in copies {
            if size.is_some_and(|want| *s != want) {
                continue;
            }
            match md5 {
                Some(md5) if bytes_of(p).is_some_and(|b| has_md5(&b, md5)) => return Some(p),
                Some(_) => {}
                // Of its size alone, the only one: none when two are, or
                // when the message says no size either.
                None if size.is_none() || copy.is_some() => return found.first().map(|(p, _)| p),
                None => copy = Some(p),
            }
        }
        copy.or(found.first().map(|(p, _)| p))
    }
}

/// Whether WeChat holds a media message's file, and its thumbnail when
/// its kind has one (None when it has not): what `wxread messages` shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    pub file: bool,
    pub thumbnail: Option<bool>,
}

/// The path in a month of `cache`, under `Sns/<shelf>` and ending `ext`,
/// of the copy `copy` (one of [`MOMENT_IMAGE`] and the others beside it)
/// WeChat caches of media `media` of Moment `post`.
fn moment(shelf: &str, post: u64, media: u64, copy: u8, ext: &str) -> String {
    let k = format!("{:x}", md5::compute(format!("{post}_{media}_{copy}")));
    let (dir, name) = k.split_at(2);
    format!("Sns/{shelf}/{dir}/{name}{ext}")
}

/// Whether `name` is one name in a directory, not a path out of it.
fn is_one_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains('/') && !name.contains('\0')
}

/// The directory WeChat keeps `chat`'s images under: the MD5 of its id,
/// in lowercase hex, as its messages' table is named.
pub fn chat_dir(chat: &str) -> String {
    format!("{:x}", md5::compute(chat.as_bytes()))
}

/// Whether `bytes` are the ones whose MD5 `md5` (hex, either case) a
/// message names: a sticker's, a file's.
pub fn has_md5(bytes: &[u8], md5: &str) -> bool {
    format!("{:x}", md5::compute(bytes)).eq_ignore_ascii_case(md5)
}

/// What a voice message's sound starts with when it is Opus, in WeChat's
/// own container of it.
pub const OPUS_RAW: &[u8] = b"#!OPUS_RAW_V1";

/// What a file is, from its first bytes: a content type,
/// application/octet-stream for what is not known.
pub fn content_type(head: &[u8]) -> &'static str {
    let at = |from: usize, magic: &[u8]| head.get(from..).is_some_and(|h| h.starts_with(magic));
    if at(0, &[0xff, 0xd8, 0xff]) {
        "image/jpeg"
    } else if at(0, &[0x89, 0x50, 0x4e, 0x47]) {
        "image/png"
    } else if at(0, b"GIF8") {
        "image/gif"
    } else if at(0, b"wxgf") {
        // WeChat's own image format, named as such: few viewers read it.
        "image/wxgf"
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        "image/webp"
    } else if at(4, b"ftypqt") {
        "video/quicktime"
    } else if at(4, b"ftyp") {
        "video/mp4"
    } else if at(0, b"#!SILK") || at(0, b"\x02#!SILK") {
        "audio/silk"
    } else if at(0, OPUS_RAW) {
        "audio/opus"
    } else if at(0, b"#!AMR") {
        "audio/amr"
    } else if at(0, b"%PDF") {
        "application/pdf"
    } else if at(0, b"PK\x03\x04") {
        "application/zip"
    } else {
        "application/octet-stream"
    }
}

/// What makes WeChat fetch a `kind`'s file it does not hold, the message
/// `id` of `chat` sent at `at`; `thumbnail` whether the answer holds the
/// thumbnail in its place.
pub fn fetch_fix(kind: &str, id: &str, chat: &str, at: &str, thumbnail: bool) -> String {
    let instead = if thumbnail {
        format!("; until then {OUT_FLAG} holds its thumbnail, which WeChat does hold")
    } else {
        String::new()
    };
    format!(
        "WeChat for Mac on this Mac does not hold this {kind}'s file (it never downloaded it, or cleared it): open message {id} in WeChat (chat {chat}, sent {at}) and let it download, then run this again{instead}"
    )
}

/// What makes WeChat fetch a thumbnail of message `id` it does not hold.
pub fn thumbnail_fix(kind: &str, id: &str, chat: &str, at: &str) -> String {
    format!(
        "WeChat for Mac on this Mac holds no thumbnail of this {kind}: open message {id} in WeChat (chat {chat}, sent {at}), which fetches it, then run this again; or leave {THUMBNAIL_FLAG} out for the file itself"
    )
}

/// What an agent is told of a sticker whose message names no address, or
/// whose address WeChat's CDN no longer serves.
pub fn sticker_fix(id: &str, served: bool) -> String {
    let why = if served {
        "WeChat's CDN no longer serves this sticker at the address its message names"
    } else {
        "this sticker's message names no address on WeChat's CDN"
    };
    format!(
        "{why}, and the copy WeChat caches is sealed under a key nobody has read: open message {id} in WeChat and save the sticker from there"
    )
}

/// What makes WeChat load a `kind` of a Moment it does not hold: media
/// `id` of the Moment `author` (as WeChat shows them) posted at `at`;
/// `thumbnail` whether the answer holds the thumbnail in its place.
pub fn moment_fix(kind: &str, id: &str, author: &str, at: &str, thumbnail: bool) -> String {
    let instead = if thumbnail {
        format!("; until then {OUT_FLAG} holds its thumbnail, which WeChat does hold")
    } else {
        String::new()
    };
    format!(
        "WeChat for Mac on this Mac does not hold this {kind} of a Moment (it keeps only what it loaded while Moments were viewed, and clears that): open {author}'s Moment of {at} in WeChat's Moments and let the {kind} load, then run this again for {id}{instead}"
    )
}

/// What makes WeChat fetch an avatar of `contact` it does not hold.
pub fn avatar_fix(contact: &str) -> String {
    format!(
        "WeChat for Mac on this Mac holds no avatar of {contact}: open their profile in WeChat, which fetches it, then run this again"
    )
}

/// What fixes asking for the thumbnail of a kind WeChat keeps none of.
pub fn no_thumbnail(kind: &str, id: &str) -> String {
    format!(
        "message {id} is a {kind}, of which WeChat keeps no thumbnail (only images and videos have one): leave {THUMBNAIL_FLAG} out"
    )
}

/// What fixes naming a message that carries no file.
pub fn not_media(id: &str, kind: &str) -> String {
    format!(
        "message {id} is a {kind}, which carries no file: pass the id of an image, video, file, sticker or voice message, as `wxread messages` answers it"
    )
}

/// What fixes a message id that is not one.
pub fn not_an_id(id: &str) -> String {
    format!(
        "{id} is not a message's id: pass one as `wxread messages` answers it (its \"id\", WeChat's server id, digits), a note's item's file_id as it answers it under note.items (note:<message>:<item>), a favorite's file_id as `wxread favorites` answers it (fav:<favorite>:<item>), or a Moment's medium's as `wxread moments` answers it under media (<the Moment's id>:<its place>)"
    )
}

/// What fixes naming a message no message database holds.
pub fn no_such_message(id: &str, account: &str) -> String {
    format!(
        "account {account} has no message {id}: pass a message's id as `wxread messages` answers it (its \"id\", WeChat's server id)"
    )
}

/// What fixes an image no key derived from the kvcomm files opens, `place`
/// the directory they are looked for in first, `windows` whether it is WeChat
/// for Windows's (under `%APPDATA%`) rather than WeChat for Mac's.
pub fn no_image_key(account: &str, place: &str, windows: bool) -> String {
    let fix = if windows {
        "log in to WeChat on this PC, which writes them"
    } else {
        "log in to WeChat for Mac on this Mac, which writes them"
    };
    format!(
        "account {account}'s images are sealed under a key derived from WeChat's kvcomm files (key_<code>_….statistic, under {place}), and none derived from those there opens them: {fix}, then run this again"
    )
}

/// What fixes a file `path` that did not decrypt for `refusal`, `source`
/// what holds it in WeChat: "the message", or a favorite.
pub fn image_refused(path: &str, refusal: image::Refusal, source: &str) -> String {
    let why = match refusal {
        image::Refusal::NotWechats => "is in none of the formats WeChat seals images in",
        image::Refusal::NoKey | image::Refusal::KeyDoesNotOpen => {
            "does not decrypt under the account's image key"
        }
        image::Refusal::Short => "is cut short: its header says more bytes than it holds",
    };
    format!(
        "{path} {why}: open {source} in WeChat to have it download it again; if it still fails, tell wxread's maintainers which WeChat version wrote it (https://github.com/sunfmin/wxread/issues)"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_lies_in_its_shelf_under_its_names() {
        let image = Media::Image { name: Some("a1".into()) };
        assert_eq!(
            image.shelf(&chat_dir("1@chatroom")),
            Some(format!("msg/attach/{}", chat_dir("1@chatroom")))
        );
        assert_eq!(image.names(false), ["Img/a1_h.dat", "Img/a1.dat"]);
        assert_eq!(image.names(true), ["Img/a1_t.dat"]);
        let video = Media::Video { name: Some("v9".into()) };
        assert_eq!(
            (video.shelf("x"), video.names(true)),
            (Some("msg/video".into()), vec!["v9_thumb.jpg".into()])
        );
        let file = Media::File { name: Some("topo(1).pdf".into()), size: Some(3), md5: None };
        assert_eq!(
            (file.shelf("x"), file.names(false)),
            (Some("msg/file".into()), vec!["topo(1).pdf".into()])
        );
        assert!(file.names(true).is_empty() && !file.has_thumbnail());
        assert_eq!(Media::Voice.shelf("x"), None);
        assert!(Media::Image { name: None }.names(false).is_empty());
        // A file's name never leads out of its month.
        for name in ["../../db_storage/x", "a/b", "..", "", "."] {
            let file = Media::File { name: Some(name.into()), size: None, md5: None };
            assert!(file.names(false).is_empty(), "file name leading out of its month: {name:?}");
        }
    }

    #[test]
    fn a_notes_item_lies_in_its_place_under_the_notes_directory() {
        let rec = || Some("58d452fe52a3cf23".to_string());
        let image = Media::NoteImage { rec: rec(), place: 3 };
        assert_eq!(
            image.shelf(&chat_dir("1@chatroom")),
            Some(format!("msg/attach/{}", chat_dir("1@chatroom")))
        );
        assert_eq!(image.names(false), ["Rec/58d452fe52a3cf23/Img/3"]);
        assert_eq!(image.names(true), ["Rec/58d452fe52a3cf23/Img/3_t"]);
        assert!(image.sealed() && image.has_thumbnail() && image.kind() == "image");
        let file = Media::NoteFile { rec: rec(), place: 4, name: Some("径山.gpx".into()) };
        assert_eq!(
            file.names(false),
            ["Rec/58d452fe52a3cf23/F/4/径山.gpx", "Rec/58d452fe52a3cf23/Dat/4/径山.gpx"]
        );
        // A note's body, which names no file of its own, by its place.
        let body = Media::NoteFile { rec: rec(), place: 0, name: None };
        assert_eq!(
            body.names(false),
            ["Rec/58d452fe52a3cf23/F/0/0", "Rec/58d452fe52a3cf23/Dat/0/0"]
        );
        assert!(!body.has_thumbnail() && body.names(true).is_empty() && body.kind() == "file");
        // Nothing found where the message names no directory, or one that
        // leads out of it.
        for rec in [None, Some("../x".to_string()), Some("..".to_string())] {
            assert!(Media::NoteImage { rec: rec.clone(), place: 1 }.names(false).is_empty());
            assert!(Media::NoteFile { rec, place: 1, name: None }.names(false).is_empty());
        }
        let out = Media::NoteFile { rec: rec(), place: 1, name: Some("../../db".into()) };
        assert!(out.names(false).is_empty());
    }

    #[test]
    fn a_moments_image_is_named_by_its_post_and_media_ids() {
        // md5("18000000000000000001_18000000000000000777_<n>"), n 2 the
        // image, 1 and 6 its smaller copies.
        let image = Media::MomentImage { post: 18000000000000000001, media: 18000000000000000777 };
        assert_eq!(image.shelf("ignored"), Some("cache".into()));
        assert_eq!(image.names(false), ["Sns/Img/cb/47aea569075262588e3e05eb6a268c"]);
        assert_eq!(
            image.names(true),
            [
                "Sns/Img/99/0defbbcd85aab7389447c3d08bec42",
                "Sns/Img/9f/38ac6f3323d5c8922c7c963d0a5f52"
            ]
        );
        assert!(image.sealed() && image.has_thumbnail());
        assert_eq!(image.kind(), "image");
    }

    #[test]
    fn a_moments_video_is_named_by_its_post_and_media_ids() {
        let video = Media::MomentVideo { post: 14720510141367799999, media: 14720510155579726 };
        let k = format!("{:x}", md5::compute("14720510141367799999_14720510155579726_3"));
        let (head, rest) = k.split_at(2);
        assert_eq!(video.shelf("ignored"), Some("cache".into()));
        assert_eq!(video.names(false), [format!("Sns/Video/{head}/{rest}.mp4")]);
        assert_eq!(video.names(true), [format!("Sns/Video/{head}/{rest}.jpg")]);
        assert!(video.has_thumbnail() && !video.sealed() && video.kind() == "video");
    }

    #[test]
    fn a_copy_wechat_renamed_is_its_name_with_a_number_before_its_extension() {
        let file = |name: &str| Media::File { name: Some(name.into()), size: None, md5: None };
        let report = file("report (1).docx");
        for copy in ["report (1)(1).docx", "report (1)(12).docx"] {
            assert!(report.copy(copy), "{copy}");
        }
        for other in [
            "report (1).docx",
            "report (1)().docx",
            "report (1)(0).docx",
            "report (1)(x).docx",
            "report (1)(1).doc",
            "report(1).docx",
            "report (1) (1).docx",
        ] {
            assert!(!report.copy(other), "{other}");
        }
        assert!(file("Makefile").copy("Makefile(2)") && file(".env").copy(".env(1)"));
        assert!(file("a.tar.gz").copy("a.tar(1).gz"));
        assert!(!file("..").copy("..(1)") && !Media::Video { name: Some("v".into()) }.copy("v(1)"));
        assert!(!Media::File { name: None, size: None, md5: None }.copy("(1)"));
    }

    #[test]
    fn a_copy_is_taken_only_when_its_size_and_md5_are_the_ones_its_message_says() {
        let bytes_of = |p: &&str| Some(p.as_bytes().to_vec());
        let ours = format!("{:x}", md5::compute("ours")).to_uppercase();
        let file = |size, md5: Option<&str>| Media::File {
            name: Some("a.pdf".into()),
            size,
            md5: md5.map(str::to_string),
        };
        let copies = [("theirs", 4), ("ours", 4), ("big", 9)];
        // Its own name of its size first; a copy before one of another size.
        let with = file(Some(4), Some(&ours));
        assert_eq!(with.pick(&[("own", 4)], &copies, bytes_of), Some(&"own"));
        assert_eq!(with.pick(&[("own", 7)], &copies, bytes_of), Some(&"ours"));
        assert_eq!(file(None, Some(&ours)).pick(&[], &copies, bytes_of), Some(&"ours"));
        // No copy whose MD5 is the message's: none taken.
        let other = file(Some(4), Some("0123"));
        assert_eq!(other.pick(&[], &copies, bytes_of), None);
        assert_eq!(other.pick(&[("own", 7)], &copies, bytes_of), Some(&"own"));
        // No MD5: the only copy of its size, never one of two.
        assert_eq!(file(Some(9), None).pick(&[], &copies, bytes_of), Some(&"big"));
        assert_eq!(file(Some(4), None).pick(&[], &copies, bytes_of), None);
        assert_eq!(file(None, None).pick(&[], &copies, bytes_of), None);
        // Without copies: a file of the message's size is taken first, else the first found.
        let none = |_: &&str| None::<Vec<u8>>;
        let sized = file(Some(5), None);
        assert_eq!(
            sized.pick(&[("new", 9), ("old", 5)], &[], none),
            Some(&"old"),
            "file of message size is taken first"
        );
        assert_eq!(
            sized.pick(&[("new", 9)], &[], none),
            Some(&"new"),
            "first found is taken when none matches size"
        );
        assert_eq!(
            Media::Video { name: None }.pick::<&str>(&[], &[], none),
            None,
            "non-file media with no found files picks none"
        );
        // Bytes are checked against the MD5 their message names, case-insensitively.
        assert!(
            has_md5(b"hi", "49F68A5C8493EC2C0BF489821C21FC3B"),
            "matching uppercase MD5 accepted"
        );
        assert!(
            !has_md5(b"ho", "49f68a5c8493ec2c0bf489821c21fc3b"),
            "mismatched lowercase MD5 rejected"
        );
    }

    #[test]
    fn a_files_first_bytes_name_its_type() {
        assert_eq!(content_type(&[0xff, 0xd8, 0xff, 0xe0]), "image/jpeg");
        assert_eq!(content_type(b"wxgf\x01"), "image/wxgf");
        assert_eq!(content_type(b"\0\0\0\x1cftypmp42"), "video/mp4");
        assert_eq!(content_type(b"\x02#!SILK_V3"), "audio/silk");
        assert_eq!(content_type(b"#!OPUS_RAW_V1\x02\x01\0"), "audio/opus");
        assert_eq!(content_type(b"%PDF-1.7"), "application/pdf");
        assert_eq!(content_type(b"RIFF\0\0\0\0WEBPVP8"), "image/webp");
        assert_eq!(content_type(b""), "application/octet-stream");
    }

    #[test]
    fn what_wechat_does_not_hold_says_how_to_make_it_fetch_it() {
        let fix = fetch_fix("image", "9015", "1@chatroom", "2025-10-09T08:53:35Z", true);
        assert!(
            fix.contains("open message 9015 in WeChat")
                && fix.contains("--out holds its thumbnail"),
            "{fix}"
        );
        assert!(!fetch_fix("video", "1", "c", "t", false).contains("thumbnail"));
        assert!(no_thumbnail("file", "7").contains("leave --thumbnail out"));
        let fix = moment_fix("video", "1:0", "Amy", "2025-10-09T08:53:35Z", true);
        assert!(
            fix.contains("open Amy's Moment of 2025-10-09T08:53:35Z")
                && fix.contains("--out holds its thumbnail"),
            "{fix}"
        );
    }

    #[test]
    fn an_image_that_does_not_decrypt_says_why_and_where_it_is_held() {
        let fix = |r| image_refused("a.dat", r, "the message");
        assert!(fix(image::Refusal::NotWechats).starts_with("a.dat is in none of the formats"));
        assert_eq!(fix(image::Refusal::NoKey), fix(image::Refusal::KeyDoesNotOpen));
        assert!(
            fix(image::Refusal::NoKey).contains("does not decrypt under the account's image key")
        );
        let short = fix(image::Refusal::Short);
        assert!(
            short.contains("is cut short") && short.contains("open the message in WeChat"),
            "{short}"
        );
    }
}
