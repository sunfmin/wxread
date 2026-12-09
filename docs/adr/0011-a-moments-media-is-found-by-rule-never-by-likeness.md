# A Moment's media is found by the rule WeChat names it by, never by likeness

`wxread moments` lists the Moments WeChat has loaded on this Mac, as `sns/sns.db` holds them: the Moment as WeChat's server sent it and its likes and comments as WeChat last loaded them. Nothing else is there: what was never shown on this Mac, and what WeChat has dropped, is not listed, and the help says so before anything else. The Moments are listed newest first by their id, whose first 41 bits are the millisecond each was posted in, so a `next` is one Moment's id. A Moment whose XML does not read is listed with its id, author and content, never dropped, as a message is (0004).

WeChat caches a Moment's media under `cache/<YYYY-MM>/Sns`, each file named by an MD5. A medium is said to be held, and is written, only when that name is derived from the Moment by the rule WeChat names it by (docs/moment-cache.md): the MD5 of `<the Moment's id>_<the medium's id>_<n>`. A medium whose file WeChat has not cached is missing, with what makes WeChat load it, like any file WeChat does not hold (0005); one whose Moment gives no id of it is named by no rule, so it has no file (its file_present null), never a guessed one.

Other readers pair a Moment's images with cached files by their size and the time they were cached; wxread does not, because a guess that is wrong hands an agent another Moment's photo as this one's, and nothing in the answer could tell it so.

## Consequences

- A cached file the rule names nothing of (docs/moment-cache.md counts 15 on one account) is never offered as any Moment's.
- A file written for a Moment's medium is its own, or nothing is written: there is no confidence to read.
- What the Moments' CDN addresses serve is not fetched: they expire, and the cached copy is what WeChat showed.
