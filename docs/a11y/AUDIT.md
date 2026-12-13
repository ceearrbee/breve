<!--
SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Accessibility audit

What holds, and what is still unknown.

## What holds today

- Every icon-only control carries a name. Each Button, ToggleButton,
  MenuButton and SplitButton in the blueprint files, and each button built in
  Rust, has an accessible label or a visible label. A tooltip doesn't count,
  because Orca reads it as a description. `tests/a11y.rs` fails the build when
  an icon-only control has no name.
- A widget built in Rust names itself. The reaction chips, the color
  swatches and the typing line each set `Property::Label`.
- High contrast follows the system, through `src/style-hc.css` and the
  watcher in `src/appearance/mod.rs`. It neutralizes the decorative hues and
  fills the selected space rail button, which is a contrast rule for a control
  that is not text.
- Reduced motion follows the system. `sheets::motion_css` removes every
  transition and animation, and the libadwaita animations follow the same
  desktop setting by themselves.
- Text scale follows the system, and each conversation keeps a size of its
  own. See `src/appearance/zoom.rs`.
- The shortcuts overlay is at `Ctrl+?`, from `src/dialogs/shortcuts.rs`.
- The default font is the system font. Atkinson Hyperlegible is one of the
  choices in Settings.
- The keyboard reaches each part. A message has a menu, and Reply, Edit,
  React and Delete keys (`src/chat/row/keys.rs`). F6 and Shift+F6 go to the next
  and the previous part of the window (`src/support/regions.rs`). Escape closes
  each secondary window. Use `crate::support::widgets::make_activatable`,
  not a bare `GestureClick`, on anything that is not a `GtkButton`.
- A message states its sender, its time, its text and each mark (edited,
  reactions, seen by, trust), and a conversation of the buddy list states its
  name, what waits and its latest message (`src/domain/announce.rs`).
- A message that arrives while the user is at the end of a conversation is
  announced (`src/chat/timeline.rs`).

## What is not known yet

- No screen reader has ever read Breve. There is no record of a session
  with Orca. Until somebody runs it, every claim here rests on the code and not
  on what a user hears. This is the largest open item.
- Initial focus of some dialogs is the default GTK gives. The four dialogs
  that open on a search field set it. Five more set no focus of their own, so
  the first focusable widget takes it. Confirm each under a screen reader.
- Tab order was not measured. It follows the order of the blueprint, which
  matches the visual order in every file read, and nobody has walked it.

## How to run the pass that is missing

```sh
just run          # never the raw binary: the settings schema is absent without it
just a11y-walk    # in another terminal: each control on screen with no name
orca --replace    # then listen
accerciser        # to read the object tree
```

`just a11y-walk` reads the tree of each Breve window that shows. Run it again
after each part that you open, because a part that is not on screen is not in
the walk.

Walk these, and write what you hear against what the screen shows: sign in, the
first-run tour, the buddy list, a conversation, a message you send, a reaction,
a thread, the member list, Settings, and device verification.

### The checklist

Write what Orca says in the column "Heard", and mark each row as pass or
fail. A row passes when Orca says each word of "Orca must say", in any order.

| Step | Orca must say | Heard | Pass |
|---|---|---|---|
| Open Breve with a saved session | the name of the window, then the buddy list | | |
| Tab to a conversation of the buddy list | the name, the count of unread messages, and the latest message | | |
| Press Menu on that conversation | the menu, then its first item | | |
| Press Enter, then F6 until the log has the focus | "log", then a message | | |
| Press Up and Down in the log | the sender, the time and the text of each message | | |
| Find a message with reactions | "Reactions", each emoji and its count | | |
| Find a message that was edited | "Edited" | | |
| Press Menu, then Escape, on a message | the menu, then the message again | | |
| Press R on a message | the composer, with the reply | | |
| Type a message and press Enter | the new message in the log | | |
| Let another person send a message | the new message, with no key | | |
| Let another person type | "is typing" | | |
| Press Shift+F6 from the composer | the log, then the header | | |
| Press Ctrl+? | the shortcuts window and its first section | | |
| Open Settings with Ctrl+comma | the window, then the first page | | |
| Start a device verification | each step and each button | | |
