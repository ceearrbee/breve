<!--
SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Writing style in Breve

The text that a user reads is plain, natural English in the style of the GNOME
Human Interface Guidelines. This covers the strings in the application, the
application metadata, the help and the documents. The comments, identifiers,
log lines and test names in the source are for developers. They use terse
technical English and the words of Matrix, the SDK and GTK, and
`CONTRIBUTING.md` gives their rules. `terms.md` doesn't apply to them.

Breve used ASD-STE100 Simplified Technical English until 2026-11-25. Its
sentence rules made the text hard to read, so they no longer apply. The term
list in `terms.md` stays: it gives one word to each concept.

## How to write

- Write verbs as verbs: "drag the divider to collapse the list".
- Use possessives and contractions: "the room's name", "you can't".
- Keep sentences short, and give one fact or one step to each.
- Use the words in `terms.md` for the concepts of this project in user-facing
  text.
- State a recommendation as a fact or as an instruction.

## Decisions that this project makes

1. **American spelling.** Write "color" and "favorites". A GSettings key is an
   identifier, so `roster-identity-colour` keeps its name. Only the text that
   the user reads changes.
2. **The warmth is visual.** Color, density, avatars and the sender palette
   carry the warmth of Breve. The words stay plain and exact, with no playful
   or marketing copy.
3. **Identifiers keep their form.** Code, paths, commands, GSettings keys, CSS
   class names, product names and quoted log lines stay exactly as written.
4. **A menu item uses header capitalization (GNOME HIG).** A small word, such as
   "in" or "to", is lower case in the middle of the label. An ellipsis marks an
   item that asks for more input, and an item that only opens a window has
   none. The test of `support::menu_case` reads each menu.
5. **A canonical string is not checked.** `docs/ste/canonical.txt` lists the
   strings that a person applied with the string editor. The gate doesn't
   check them, because the person chose the words. Delete a line to check that
   string again.

## What the gate checks

The `ste` test target (`crates/ste/src/rules.rs`) reports three kinds of word:

- filler, such as "in order to" or "prior to",
- Latin abbreviations, which become "for example" and "that is",
- British spelling.

Grammar, tone and the choice of words need a person.

`tests/ste/scan.rs` holds the truth, in `Tier::enforced`. This table records the
state at the last update, so a reader knows what to expect from `just ste`.

| Tier | Findings | Gate |
|---|---|---|
| strings | 0 | enforced |
| metadata | 0 | enforced |
| help | 0 | enforced |
| docs | 0 | enforced |

The help tier is the Mallard pages under `help/`, which the user opens from
the application. The docs tier covers `CODE_OF_CONDUCT.md`, `CONTRIBUTING.md`,
`README.md`, `SECURITY.md`, `TOOLING.md` and each Markdown file under `docs/`.

## Run the gate

```sh
just ste      # report every tier
just check    # the gate runs inside nextest
```

A tier that is clean turns on in `tests/ste/scan.rs`, in the same commit that
makes it clean. After that the tier fails the build.
