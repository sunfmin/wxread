# The path to leave a group through WeChat's window

How `wxread group leave` leaves a group in WeChat for Mac 4.1.15 by doing what a person does in its window: a key, a menu, a screenshot, text recognized in it, a click. The decision to take this path is ADR 0015, and how the chat opened is told to be the group is ADR 0017; this is the path itself. `crates/leave` decides each step and `crates/cli/src/window.rs` drives the window; the screens of real runs are kept, as their text, in `crates/leave/screens`. `docs/leave-group/wxwin.swift` is the Swift prototype that first found the path; it is not shipped.

## Seeing and acting

WeChat 4.x draws its window itself (Qt): Accessibility sees its menus and three window buttons, nothing inside it (`AXManualAccessibility` and `AXEnhancedUserInterface` are refused, -25205 and -25208). A menu is pressed through Accessibility; everything inside the window is found by macOS's text recognition (Vision, accurate, `zh-Hans` and `en-US`) on a screenshot of the window (`screencapture -l`), in its points, and compared folded (`wxread_leave::fold`). Each label is read in English and in Chinese.

Text goes in through the pasteboard, put back after. Typing does not work: with a Chinese input source typed letters stay in composition, and synthetic key events carrying text fill the field without WeChat searching.

## The path

0. **The Mac is left alone**: the keyboard and mouse untouched for `IDLE_SECONDS`, waited for at most `IDLE_WAIT_SECONDS`, once a run.
1. **WeChat to the front**: Accessibility's `AXFrontmost` set, then read back until true (`NSRunningApplication.activate()` was not always honored). Its main window, by its name (`Weixin`, `WeChat`, `微信`), is raised over its others (`AXRaise`, `AXMain`): with a file open in a window of its own, Edit › Search was not in the menus. A click on an inactive window only activates it, so WeChat is made the front before each click; the app that was in front gets it back at the end.
2. **Search**: Escape, Edit › Search, the name pasted (in two of the prototype's 14 runs it did not land). The matches are listed in a window of WeChat's own over the main one (layer 3), not in the main window's screenshot; Return there opens WeChat's search of the internet, not the chat. Headings are not relied on: a chat listed is a line that reads the name, indented past its avatar; a name too long for the list is cut short, its ellipsis read as `.`, `...` or `…`. The closest is clicked; a chat not told to be the group is passed for the next, at most `MAX_MATCHES`.
3. **The chat**: told to be the group by its title's member count, the digits in the title's last parentheses whatever the name before them reads as, and by its newest messages (ADR 0017). It opens at its bottom; a message is found by a part of its text (a card by its title, summary or source, cut short at the bubble's edge), an image or a sticker by its sender's name or its minute; emoji read as anything, so they are folded away. A group of the name the account has left shows its title with no count, and is passed.
4. **The chat info**: the `···` at the title row's right end has no text, so it is found by position (34 points from the window's right edge, 27 from its top), and told open by its **Group Name** (群聊名称) label. It toggles, so it is not clicked when the panel is open.
5. **Leave** (退出群聊): the red text at the panel's foot. Groups of up to 356 members showed it without scrolling; when it is not seen, the panel is scrolled, at most `MAX_SCROLLS` times.
6. **The confirmation**: a window of its own (280 × 194 points), read inside its frame in the main window's screenshot, since a screenshot of it alone gave WeChat's whole window squeezed into it. `You will leave the group chat` (退出群聊), the name quoted below it, maybe wrapped, down to the **Clear Chat History** box, left unticked; **Cancel** (取消) and **OK** (确定), each found by its text.
7. **OK**, with `--yes`; `--dry-run` clicks nothing past the chat. Anything not read as expected stops the path, and a confirmation already up is cancelled.

## After: what shows the account has left

The databases are read every `POLL_MILLIS` after OK. The chat's newest message becomes WeChat's notice of leaving (type 10000, sent by the account, no server id) about a second after OK; the account's id leaves the group's members seconds later (11 s on a group of 500). The notice's text is in WeChat's language, so its kind and sender tell, not its words. The chat stays in `wxread chats` and the group in `wxread contacts`; in the window, the title loses its count.

Not seen: whether an owner leaving a group with members is asked to hand it over first.

## The permissions

The app that runs it (the terminal, or the agent's host) needs **Accessibility**, without which keys and clicks are dropped with no error, and **Screen Recording**, without which `screencapture -l` answers `could not create image from window`. `wxread doctor` says whether each is granted.

## The runs

On 2026-10-20, WeChat 4.1.15 in English: `--dry-run` over 17 groups told every one, 1.8 to 5.2 s a group; two of 500 members each were told apart by their messages, two fed the same ads by their counts. `--yes` left one of the 500, 17.6 s in all, waiting for the membership. Opening a group's chat marks its messages read, as a person opening it would.
