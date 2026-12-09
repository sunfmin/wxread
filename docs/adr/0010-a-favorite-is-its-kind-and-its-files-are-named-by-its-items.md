# A favorite is answered as its kind, and its files are named by its items

`wxread favorites` reads `favorite/favorite.db`, where WeChat for Mac 4.x keeps each favorite as one row of `fav_db_item`, its XML in `content`. As with messages (0004), a favorite is answered as one of a closed set of kinds, its kind's fields in an object named by the kind, beside its type and content as WeChat keeps them. Its kind is told by its type, so a favorite whose XML does not read is still its kind, its fields null; a type wxread does not know is `unknown`, never dropped and never an error. A chat history and a note are their items, each as its kind.

A favorite's file lies under `business/favorite/data`, its thumbnail under `business/favorite/thumb`, named by the MD5 of its item's `dataid`, `fullmd5` (`thumbfullmd5`) and `_data` (`_thumb`): the rule that named 819 of the 820 files of a real account's favorites, the last a thumbnail whose item names no `thumbfullmd5`, named with it empty. Every one of them is sealed as an image is (V2 under the account's image key), a note's HTML body as much as an image, so `wxread file get` unseals a favorite's file whatever it is, checked only by its padding, and writes one WeChat did not seal as it is.

A file is named by its item, `fav:<favorite>:<item>`, since a favorite (a chat history, a note) can hold several; `wxread file get` takes that id beside a message's, and answers one WeChat does not hold as missing, as 0005 does.

Favorites are listed newest first by `update_time`, then `local_id`, so a `next` names one place; a note edited since moves to the top.

## Consequences

- A favorite's source is read from its `<source>`: in a group `fromusr` is the group and `realchatname` the member who said it; in a direct chat `fromusr` said it, to `tousr`. The row's own columns of the same are read only when the content does not.
- `file_present` and `thumbnail_present` are looked for only for the favorites on the page answered.
- WeChat downloads a favorite's file only when it is opened in its Favorites, so most are missing; the fix says to open that favorite.
- A note's body is HTML without a header, so its content type is `application/octet-stream`; its paragraphs are its text items in the listing.
- WeChat may hold the key of `favorite/favorite.db` only once its Favorites has been opened, so keys without it are an error saying to open Favorites and read the keys again. An account with no `favorite/favorite.db` has no favorites, not an error.
