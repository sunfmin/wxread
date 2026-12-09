# The watch answers each new message as one JSON line, read from the WAL as it grows

A reader that wants the account's new messages as they come had only `wxread messages --chat <id> --from <t>`, per chat, run again and again, each run decrypting the whole message database again (0003). `wxread watch` is one run that stays: it reads each message database once, then only what WeChat writes to it, and answers each new message of any chat of the account as it reads it.

## What it answers

- **One JSON object per line**, flushed as written: first `{"start": …}`, where the watch starts, then one `{"message": …}` per new message, as `wxread messages` answers it, its `chat` beside it. An answer that waited to be whole would never come, since the watch has no end. `wxread watch --help` says so in its **What it answers**, and the manual's opening says it of every command but this one (0018).
- **A failure is every command's**: one line `{"error": "…"}` naming its fix, then exit 1.

## How it reads

- At start it decrypts each message database and its WAL once into memory (0003), noting of each chat's table its highest `local_id`, and how far it read the WAL. Given `--from <t>`, it first answers every message sent at or after `t`, in the order below, then watches.
- When a database's WAL grows, it decrypts and lays over only the frames past those it read, of the same generation, whose checksums hold, through the last that ends a commit, as 0003 does; a frame past the last commit is read when its commit comes. After a checkpoint (new salts, or a WAL shorter than was read) it reads that database whole again.
- **A new message database** (`message_<n>` appearing) is read whole, every row of it new.
- Which frames are new is `wxread-sqlcipher`'s, which messages are past the marks the pure crate `wxread-watch`'s, both checked by Flux (0002).

## What it guarantees

- **No message answered twice, none skipped**: what is past the last answered is, of each chat's table in each database, the rows above the highest `local_id` answered of it, which SQLite's AUTOINCREMENT never reuses.
- **The order**: what one read finds is answered as `wxread messages --oldest-first` orders it, and reads in the order made, so a message written late is answered when written.
- **A key that stops opening its database**, or a new database the keys do not open, is a failure line naming the database and its fix, `sudo wxread keys`, then supplying the keys again, and the watch exits: never silence, never a watch that goes on answering only some of the chats.
- It sends nothing, marks nothing read and touches nothing of WeChat's: it reads files, as every reading command does. Nothing is kept between runs, and a row rewritten once answered (a recall, 0004) is not answered again.

## Considered

- **Watching by time**: a message synced late has an earlier time than one answered, and would be skipped; the row mark has no such gap.
- **Polling alone**: it answers late by the interval; FSEvents, on an idle Mac, at once (macOS only, 0001).
