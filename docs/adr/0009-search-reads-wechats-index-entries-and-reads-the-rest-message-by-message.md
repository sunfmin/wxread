# Search reads WeChat's own index entries, and what it has not indexed yet message by message

`wxread search` finds messages through WeChat's own full-text index of the chats, `message/message_fts.db`, wherever the account has one, and says so (`"searched": "wechat_index"`). Its FTS5 tables use WeChat's own tokenizer, which only WeChat registers, so `MATCH` cannot run outside WeChat; but their content tables are plain, one row a message: its text, chat, `local_id`, `sort_seq`, type and time. wxread finds the query in that text, ignoring case and whitespace; it does not reimplement WeChat's tokenizer to read the inverted index, whose format is WeChat's private one and changes with it.

The index lags the chats: `message_fts_v4_range` says which `local_id`s of each chat and message database it holds, and the newest messages are not in it yet. Those rows, and every chat of a database no range names, are read message by message, each searched by the same text taken from its kind (`wxread_search::searchable`). The two never overlap, so each message is found once. An account with no index is searched message by message throughout (`"searched": "messages"`).

## Consequences

- A search costs a read of the index's entries (text only) and of the rows it found, plus the unindexed rows: about a second on an account of 60,000 indexed messages.
- The keys must open `message/message_fts.db` when the account has one, as every database a command reads.
- What WeChat indexes is the reference for what a message is searched by: a kind whose text WeChat indexes and `searchable` does not take is found while it is indexed and missed while it is not. Checked against a real account, the two agree but for kinds wxread reads as `unknown`; a channels feed, whose text is only in its `<finderFeed><desc>`, agrees since its link is that description.
- An entry does not name its database, so where two ranges hold its `local_id` each is tried, and only a row whose time and order match the entry is answered; an entry whose message is gone (deleted since) answers nothing.
- A query is one text found inside words, not WeChat's word matching: "crag" finds "crags".
- Whitespace in the query and in the text searched decides nothing, the index's entries and the rows read message by message alike: "15万行" finds "15 万行" and the other way round, since people and input methods space Chinese, Latin text and digits inconsistently. A query of several words therefore also finds them run together ("top o" finds "topo").
