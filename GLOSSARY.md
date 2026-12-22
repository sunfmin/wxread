# wxread

wxread reads what WeChat for Mac 4.x keeps on the Mac it is logged in on:
its own encrypted databases and files, read where they lie.

## Language

**Data directory**:
The directory WeChat for Mac keeps every account it has logged in on this Mac in.
_Avoid_: container, WeChat folder

**Account**:
One WeChat identity logged in on this Mac, and the directory of its own under the data directory that holds its databases.
_Avoid_: user, profile, login

**Database**:
One of an account's encrypted SQLite files.
_Avoid_: db file, store

**Message database**:
A database of messages: `message_<n>` (people and groups) or `biz_message_<n>` (official accounts); a chat can be in several.
_Avoid_: shard

**Key**:
The secret that opens one database; each database has its own, and only the running WeChat holds it.
_Avoid_: password, passphrase, DB key

**Contact**:
A person, group or official account (`gh_…`) known by id.
_Avoid_: friend, buddy

**Contacts**:
One database read supplies names, group members and notices. `group leave` reads membership afresh when checking for a departure.

**Group**:
A contact (`<n>@chatroom`) with an owner, members and a notice in one chat.
_Avoid_: chatroom, room, group chat

**Member**:
Someone in a group, possibly outside the account's contacts, with any name they set there.
_Avoid_: participant, user

**Leave**:
The account ceasing to be a member of a group (退出群聊), by its own choice; it cannot rejoin unless a member invites it back. The group's chat stays, and WeChat writes a notice into it.
_Avoid_: quit, exit, unsubscribe

**Top sender**:
Of a group, who sent the most of its newest messages WeChat on this Mac holds: what tells a group one sender posts ads into from one people talk in.
_Avoid_: spammer, owner

**Notice**:
What a group pins for its members (群公告): its text, who posted it and when.
_Avoid_: announcement, bulletin

**Remark**:
What the account calls a contact, set by the account and seen only by it (备注).
_Avoid_: alias, nickname, note

**Display name**:
WeChat uses the first available name in this order — the account's remark, the name in this group, the contact's own name, then the name on the message or post. An unnamed group uses its members' display names. Every answer names a person, group, official account or chat as `{id, display_name}` (docs/adr/0014-every-person-an-answer-names-is-id-and-display-name.md).
_Avoid_: name, label, shown name

**Official account**:
A contact that publishes (公众号), its id `gh_…`, whose messages are kept apart from the chats.
_Avoid_: public account, subscription, biz account

**Article**:
One piece an official account published, with its title, digest, url and cover; one push of an official account's holds one or several.
_Avoid_: post, news, biz message

**Moment**:
One post to Moments (朋友圈): its author, when, its text, location, link and media, and the likes and comments on it, as WeChat on this Mac last loaded it (docs/moment-cache.md).
_Avoid_: post, feed, timeline item, SNS

**Chat**:
A conversation the account has: direct, with one contact, or in one group.
_Avoid_: session, conversation, thread

**Folder**:
An entry of WeChat's chat list that holds others and has no messages of its own: the folded groups (折叠的群聊), subscription accounts (订阅号消息), service accounts (服务号) (docs/adr/0012-a-folder-of-wechats-chat-list-is-answered-as-a-folder.md).
_Avoid_: placeholder, holder, group folder

**WAL**:
The file beside a database holding WeChat's writes since the last checkpoint.
_Avoid_: journal, log

**Frame**:
One page as the WAL holds it, with the header that names its page.
_Avoid_: WAL entry, record, block

**Checkpoint**:
WeChat moves the WAL's frames into the database and restarts the WAL with new salts. The watch reads the database whole again (ADR 0019).
_Avoid_: flush, sync, compaction

**Database read**:
The database in memory together with the position through which its committed WAL frames have been applied.

**Watch**:
One run of `wxread watch`: it reads each message database once, then only the frames WeChat adds, and answers each new message of any chat as one JSON line, until it fails or is stopped.
_Avoid_: stream, subscription, tail, listener

**Mark**:
Of each chat's table in each message database, the highest row the watch has answered; a message is new when its row is above it, whatever its time.
_Avoid_: watermark, checkpoint, offset, cursor

**Cursor**:
What a list answers to get the page after: where the page ended, so nothing is kept between runs.
_Avoid_: token, offset, page number

**Message**:
One thing said in a chat, by the account or another contact, at one time.
_Avoid_: msg, record, entry

**Kind**:
What a message is (text, image, voice, file, link, and so on), whatever number WeChat stores it under.
_Avoid_: type, msg type

**Solitaire**:
A 接龙: a list a group's members add themselves to under its title, each message of it the whole list as it then stood.
_Avoid_: chain, sign-up, poll, relay

**Entry**:
One line of a solitaire: its number in the list, the member who added it, what it says and when.
_Avoid_: item, row, signup

**Call**:
A voice or video call in a chat, as the bubble WeChat leaves of it: whether it connected and for how long, or was cancelled, declined or missed.
_Avoid_: VoIP, phone call

**Sender**:
The contact who said a message, `{id, display_name}`: by id, and shown by their display name. A recall's is who recalled it; WeChat's other notices have none.
_Avoid_: author, from, user

**Notice**:
A message WeChat itself writes into a chat: a recall, a join or leave, a rename, and the like.
_Avoid_: system message, event

**Full-text index**:
WeChat's own index of the chats' messages, the text it searches each by; the newest are not in it yet.
_Avoid_: FTS, search index, fts db

**Media**:
Images, videos, voice messages and other files a message, Moment or favorite carries. For each medium the reader returns file or thumbnail bytes in memory, reports it missing or explains the error.
_Avoid_: attachment, resource

**Re-signing**:
Signing the WeChat app again, ad-hoc, so root may read the running WeChat's memory; undone by reinstalling WeChat.

_Avoid_: patching, cracking, unsigning
**Transcription**:
The text WeChat heard in a voice message, made only when the account chose to convert it to text in WeChat (转文字); wxread never transcribes.
_Avoid_: transcript, speech-to-text, caption

**Thumbnail**:
A small copy of an image or video that WeChat may keep even when the file is missing.
_Avoid_: preview, thumb

**Missing**:
WeChat on this Mac never fetched a file or avatar, or cleared it. The answer gives the thumbnail if available and tells how to fetch the original.
_Avoid_: not found, absent, deleted

**Favorite**:
Something the account saved in WeChat's Favorites (收藏), by its own id: a text, a link, an image, a video, a file, a voice message, a place, a chat history, a note and the like, with where it was saved from and the tags the account gave it.
_Avoid_: bookmark, collection, saved item, star

**Note**:
A page of paragraphs, places, images and files written in WeChat (笔记), saved as a favorite or sent into a chat; its parts are its items, read the same either way.
_Avoid_: memo, document, record

**Item**:
One part of the data list WeChat keeps for a favorite or a note sent into a chat, such as a message in a chat history, a paragraph or an image. A favorite's file id names both the favorite and its item (docs/adr/0010-a-favorite-is-its-kind-and-its-files-are-named-by-its-items.md).
_Avoid_: data item, element, entry

**Image key**:
The key an account's V2 images are sealed under, derived from the code in WeChat's kvcomm files' names and the account's id, and told by the image it opens; unlike a database's key, it needs no memory read.
_Avoid_: image password, dat key

**Avatar**:
The image WeChat shows for a contact or a group, as its head image database holds it.
_Avoid_: profile picture, head image, icon

**Finding**:
One thing `wxread doctor` found wrong, and the line that fixes it.
_Avoid_: issue, warning, check
