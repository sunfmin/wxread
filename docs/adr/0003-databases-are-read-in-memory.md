# Databases are decrypted into memory, their committed WAL frames laid over them

A command reads one of an account's databases by decrypting it and the `-wal` beside it into memory and opening the result read-only from memory with `sqlite3_deserialize`, its sorting kept in memory too, rather than decrypting to a file. No decrypted byte is written to disk, not to a temp file and not beside WeChat's: the keys open the whole of a person's chats, and a decrypted copy left on disk would outlive the run that made it. The WAL's committed frames are laid over the pages rather than left out because WeChat checkpoints rarely, so what was said last is often only there.

The page format is as wechat-cli and wechat-decrypt found it, and as bizkernel's wechat-intake reads it; it lives in the pure crate `wxread-sqlcipher`, which is checked by Flux like every pure crate (0002).

## Consequences

- Every run decrypts again what it reads: a command costs a read of the databases it names, and nothing is cached between runs.
- A key that no longer opens its database is refused before anything is read, naming the database and the fix (`sudo wxread keys`, then supply them again), never read as garbage.
- A database larger than memory cannot be read; WeChat's are megabytes to a few hundred.
- The tests' synthetic accounts are made in memory too, from `wxread-schema`'s declarations, encrypted with `wxread_sqlcipher::encrypt` and given a WAL by `wxread_sqlcipher::wal`, so a test that no decrypted byte reaches the disk checks wxread alone.
