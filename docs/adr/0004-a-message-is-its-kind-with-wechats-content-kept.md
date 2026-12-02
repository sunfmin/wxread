# A message is answered as its kind, with WeChat's content and type kept beside it

`wxread messages` answers each message as one of a closed set of kinds, its kind's fields in an object named by the kind, and beside them, always, the content as WeChat keeps it and WeChat's type and subtype. A message whose type wxread does not know, or whose XML does not read, is `unknown`: never dropped and never an error, since an agent can still read its content and type, and a run that failed on one odd message would hide the whole chat.

The kinds and their XML are as bizkernel's wechat-intake and wechat-cli found them; reading them is the pure crate `wxread-messages`, tested on content alone.

Messages are listed newest first, as chats are, in an order total enough that a `next` names one place and each message is on one page however many share a second.

## Consequences

- A new kind is a new name in the set and in `wxread messages --help`; until then its messages are `unknown` with their content.
- Media is named, not fetched: each media kind says what finds its file, and fetching it is a command of its own.
- A recall is a kind, not a flag on the message it recalled: WeChat rewrites that message's row into the recall's notice, so the original is no longer there to flag.
- A recall's sender is who recalled it, found from the name its notice shows them by, and only when exactly one member goes by it: none rather than a guess, since WeChat for Mac keeps no id of them.
- A 接龙 (solitaire) is read from WeChat's own record of it, never from the lines its text shows, so an entry is told from the next however many lines it holds; a 接龙 with no id in that record answers it null rather than an id wxread made up.
- A group's notice posted into its chat is `group_notice`, its poster in the shape `wxread group` answers a notice's: a Notice is one thing whichever command answers it. It is not one of WeChat's own notices: a member posts it, and WeChat indexes its text, so `wxread search` finds it by that.
