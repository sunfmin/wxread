# Every person an answer names is its id and display name

Each command named the people in its answer its own way (a sender's `sender` and `sender_name`, a quote's `name`, a Moment's author `{id, name}`, a favorite's `from` and `from_name`, a joiner a bare id) and worked their names out apart, not the same way: a search's chat name left out what names an unnamed group, and what a forward gave a sender was kept over the account's remark. An agent could not read one shape everywhere, and a remarked contact appeared under two names, as an agent found trying the released 0.1.1 across commands on a real account.

Every person, group, official account and chat an answer names is now `{id, display_name}`, the same shape in every command, and `wxread --help` says the rule once.

`id` is the contact's id, null when WeChat names someone only by a name (a forward's sender, a quote without its sender's id). `display_name` is the contact's as `wxread contacts` answers it: the account's remark, else (in a group's messages) the name the member set in it, else their own name, else the name the message, post or favorite itself gives; a group with no name of its own by its members' names; `""` for none, never null. The object is null when nothing names anyone (WeChat's own notices have no sender).

## Consequences

- One function in the effect crate (`contacts::display_names`) says what each contact is shown as, read the way `wxread contacts` reads it; `moments`, `articles`, `favorites`, `search`, `file get` and `voice` use it instead of their own reading of the contact table. Within a chat's messages, `wxread_messages::Names` adds the name in the group, as the glossary's display name says.
- One function makes the shape (`wxread_answer::person`, beside what else every answer is written with, so `favorites` and `messages` share it though `messages` reads a note through `favorites`); a kind's fields carry each person with the name the message gives them, and naming them is one step (`Names::name`; a favorite's or a note's items, `wxread_favorites::name_senders`) applied wherever a kind holds a person.
- A field that is a name but not a person keeps its own key: a renamed group's new `name`, a place's `name`, a file's `name`.
- `wxread voice` now reads contact/contact.db, for its chat's display name, so its keys must open it.
- `account`, the account's directory as doctor names it, is not a contact and stays a string. The account as a contact is `own_id`, beside it in `messages` and `search`: the id a sender is compared with, so no caller takes it out of the directory's name.
