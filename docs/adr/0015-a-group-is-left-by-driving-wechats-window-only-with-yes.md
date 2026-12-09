# A group is left by driving WeChat's window, only with --yes, checked before and after

The account's owner wants to leave the groups that are only ads, found by reading them with wxread. Leaving a group changes the account, and a group left cannot be rejoined by the account alone; someone in it has to invite it back. So wxread leaves a group the way a person does, in WeChat's own window, and only when it has proved the group is the one asked for.

## How

- **It acts only with `--yes`.** Without it, the command answers the group it would leave (its id, display name and members, as `wxread group` answers them) and the steps it would take, and touches nothing.
- **It never acts on a guess.** Each step is found and checked on a fresh screenshot of WeChat's window, by the text macOS recognizes in it, along the path docs/leave-group.md records. Before Leave is clicked the opened chat must be proved the group (how, 0017); before OK the confirmation must quote its display name. Anything not read as expected stops the path, and a confirmation already up is cancelled.
- **What it answers it did is what the databases say afterwards.** The account has left when its id is no longer among the group's members, which on WeChat 4.1.15 the databases show within seconds; the notice WeChat writes into the chat comes with it. Not seen within the time it waits, the answer says the leave is not confirmed and what the window last showed, never that it worked.
- **The person at the Mac comes first.** It starts only after the keyboard and mouse have been left alone for a few seconds, holds WeChat in front for the seconds the path takes, and gives the front back to the app that had it.

## Why the window, and not WeChat's code

WeChat for Mac has no API for leaving a group, and on 4.1.15 Accessibility reaches only its menus and three window buttons, so no control can be pressed by name. Calling its leave-group function inside its process instead means injecting code into an app the account's chats run through, which WeChat's client can tell, putting the account at risk, and finding the function again in every build. Driving the window does what a person does, survives any build whose screens read the same, and when a screen changes it stops instead of doing something else.

## Consequences

- wxread changes the account: `wxread resign --yes` and leaving a group with `--yes` are the two commands that change anything, each only when told.
- The path is bound to how WeChat's screens read (docs/leave-group.md): one that reads otherwise is refused at the step that no longer matches, and the path is found again.
- Opening the group's chat marks its messages read, as a person opening it would.
- It is built into wxread, in Rust, with no helper beside the binary; the Swift prototype under docs/leave-group/ is not shipped.
- What decides is pure and checked by Flux (0002); what touches the window is a thin layer around it. The gate cannot drive a WeChat window, so the path on a real Mac is checked by hand.
