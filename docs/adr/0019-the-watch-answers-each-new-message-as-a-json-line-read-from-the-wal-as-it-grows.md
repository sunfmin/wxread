# The watch answers each new message as one JSON line, read from the WAL as it grows

A reader that wants the account's new messages as they come (an assistant drafting replies beside a person who answers in WeChat) had only `wxread messages --chat <id> --from <t>`, per chat, run again and again; each run decrypts the whole message database again (0003), megabytes to a few hundred. `wxread watch` is one run that stays: it reads each message database once, then only what WeChat writes to it, and answers each new message of any chat of the account as it reads it.

## What it answers

- **One JSON object per line on stdout**, each a whole line, flushed as it is written. The first line says where the watch starts: `{"start": {"from": …, "databases": [{"database", "newest"}]}}`, each message database and the newest message it held when the watch began, or `--from <t>` when given. Then one line per new message, `{"message": {…}}`, the message as `wxread messages` answers it (its kind with WeChat's content and type kept, 0004; its sender `{id, display_name}`, 0014) and beside it its `chat`, `{id, display_name}` too.
- **A failure is every command's**: one line `{"error": "…"}` naming its fix, then exit 1. Nothing after it.
- **Why a stream.** It is the one departure from "each command prints one JSON object": an answer that waited to be whole would never come, since the watch has no end, and a reader that wants the next message wants it now. A line is one object, so a reader parses each line as it parses any other answer. `wxread watch --help` says so in its **What it answers**, and the manual's opening says it of every command but this one (0018).

## How it reads

- At start it decrypts each message database (`message/message_<n>.db`) and its WAL once into memory, as 0003 does, and notes of each the highest row (`local_id`) of each chat's table and how far it read the WAL: its generation (the salts in its header) and the last frame it laid over. Given `--from <t>`, it first answers every message sent at or after `t`, in the order below, then watches.
- It then watches the account's `db_storage` with FSEvents. When a database's WAL grows, it decrypts and lays over only the frames past those it read, of the same generation, whose checksums hold, through the last that ends a commit, as 0003 does; a frame past the last commit is read when its commit comes.
- **A checkpoint restarts the WAL**: WeChat writes a new header with new salts and frames from its start. A WAL whose salts are not the generation read, or that is shorter than what was read, means the database moved on under it, and the watch reads that database whole again, database and WAL, as at start.
- **A new message database** (`message_<n>` appearing) is read whole, every row of it new.
- No decrypted byte reaches the disk, as 0003: what was read stays in the run's memory.

## What it guarantees

- **No message answered twice, none skipped**: what is past the last answered is, of each chat's table in each database, the rows above the highest `local_id` answered of it, which SQLite's AUTOINCREMENT never reuses. A WAL that grows, a checkpoint that makes it read a database whole, a chat's table that appears, and a database that appears are all read against that mark; a table or database the watch had not seen has none, so all its rows are new.
- **The order**: what one read finds is answered oldest first, by when each was sent, then `sort_seq`, then database and row, the order of `wxread messages --oldest-first`; reads are answered in the order they were made. A message WeChat writes late (synced from the phone, sent from another device) is answered when it is written, after those read before it, whatever its time.
- **A key that stops opening its database**, or a new database the keys do not open, is a failure line naming the database and its fix, `sudo wxread keys`, then supplying the keys again, and the watch exits: never silence, never a watch that goes on answering only some of the chats.

## What it does not do

- It sends nothing, marks nothing read and touches nothing of WeChat's: it reads files, as every reading command does.
- Nothing is kept between runs. A watch begun again starts where its start line says, at the newest messages then or at `--from`; what was said while none ran is read with `--from` the time the last one answered last.
- A row WeChat rewrites after it was answered (a recall rewrites the message it recalls, 0004) is not answered again: it is not a new message. `wxread messages` reads it as it now stands.

## Pure parts

Two decisions are pure crates, checked by Flux like every one (0002), the effect crate only feeding them bytes and rows:

- **Which frames are new**: given a WAL and how far it was read (its generation and the last frame laid over), the committed frames past it, or that the database must be read whole again. In `wxread-sqlcipher`, beside the reading of the WAL it extends.
- **Which messages are past the last answered**: given each table's mark and the rows read, those above it in the order they are answered, and the marks after them. In a new pure crate `wxread-watch`, listed in `verify.sh`'s `PURE`.

## Considered

- **`wxread messages` run in a loop.** What the reader had: each run decrypts every message database again and is per chat.
- **Watching by time** (messages after the newest one answered). A message synced late has an earlier time than one already answered and would be skipped; the row mark has no such gap.
- **Answering a rewritten row again, as a change.** It would answer one message twice, and needs every answered row's content kept to tell a rewrite; left to a decision of its own if a reader needs recalls as they come.
- **Polling the files' sizes** instead of FSEvents. It wakes when nothing changed and answers late by the interval; FSEvents is macOS's, and wxread is macOS only (0001).

## Consequences

- The watch holds each message database decrypted in memory for as long as it runs, as one command holds it for its run.
- Its tests grow a synthetic account's WAL in memory with `wxread_sqlcipher::wal`, frame by frame and across a new generation, and check the lines the binary answers.
