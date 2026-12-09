# The group a chat opened is told by its member count and newest messages, not by its name read off the screen

0015 told the chat a leave opened by its name. macOS's text recognition reads names wrong in ever new ways (`—` as `一`, a name cut short), and each misreading was found only by a leave stopping on it. So which group is open is no longer told by its name.

## How

- **The name is only searched for.** The chats the search lists are compared with the display name loosely (`fold`: full-width made ASCII, every dash and `一` made `-`, a circled number made its digits, a cursor and every emoji dropped; a name cut short compared with as much of the name as it holds), and the closest is opened, a quarter of its characters at most read otherwise.
- **The chat is the group when what it shows is what the databases hold of it.** Its title's member count is the group's, and most of the newest messages the databases hold (up to 8) are found in the chat, in order: each by a part of its text, else its sender's name or its minute. At least two must be found, or the one it has; when neither decides, nothing is clicked.
- **A chat that is not the group is passed.** Every step looks at the window again until its screen comes, for a few seconds at most; a chat not told to be the group by then is passed for the next chat the search lists, up to four.
- **The confirmation still quotes the name**, compared folded: by then the chat was told to be the group, and the confirmation only has to be its.
- **--dry-run** searches for and opens every group's chat, tells each, and clicks nothing more, so a batch is checked in one run before any is left.
- **The leave is still told by the databases, and sooner.** Besides the account no longer being among the members (0015), the chat holding the notice WeChat writes when the account leaves tells it: a system message of the account's own, never sent to the server, written after OK. On a group of 500 it came a second after OK, the membership eleven seconds after.

## Considered

- **The member count alone.** Groups fed the same ads have the same messages, and groups of a name have counts alike (two of one account's had 500 each); the count tells the first apart, the messages the second, so both must hold.

## Consequences

- A group whose display name another of the account's groups shares is no longer refused: the chat opened is told by what it shows.
- A group whose chat shows none of the newest messages WeChat on this Mac holds cannot be left by wxread: it stops and says what it read.
- Every database is read once a run, before the window is touched; only the chat's newest message and the membership are read again after OK, every 200 ms.
- The window is held for the whole run: the Mac is waited for to be left alone once (1 s, at most 30 s), and the front given back after the last group. 0016's ten seconds a group no longer hold.
- Every wait looks at what it waits for (the window, the databases) again until it comes, for a few seconds at most; none sleeps a fixed time.
