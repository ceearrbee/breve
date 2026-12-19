<!--
SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Contributing to Breve

Breve is a Matrix client for the GNOME desktop, built with GTK4 and libadwaita
and running on Wayland. It's laid out like the classic instant messengers: a
buddy list, a window or tab for each conversation, and dense, colorful rows.
[README.md](README.md) describes what it does today.

This document explains how the code is organized and what every change needs.

## Language

Text that users read is plain English in the style of the GNOME Human
Interface Guidelines. That covers app strings, metadata, help and documents.
Use verbs, possessives and contractions, and keep sentences short. Comments in
the code follow their own rules. See [Comments](#comments).

- [docs/ste/STYLE.md](docs/ste/STYLE.md) has the style rules.
- [docs/ste/terms.md](docs/ste/terms.md) has the one term to use for each
  concept in user-facing text.
- `just ste` reports filler words, Latin abbreviations and British spelling.
  `just check` runs the same check.

Read `docs/ste/STYLE.md` before writing text for this repository.

## Design and visual language

Breve adds color and density on top of plain Adwaita and follows the GNOME
HIG. Color, density, avatars and the sender palette set the tone. UI text
stays plain. To make a screen feel warmer, change the visual tokens.

- Use libadwaita widgets and patterns, so the app follows the system's light,
  dark, accent and contrast settings.
- Style surfaces with libadwaita's named colors, such as `@view_bg_color` and
  `@window_fg_color`. For the accent, use the two tokens at the top of
  `src/style/tokens.css`: `breve_fill` for fills and `breve_ink` for text and
  lines. Don't read `@accent_color` or `@accent_bg_color`. For lines, use
  `alpha(currentColor, 0.15)` instead of `@borders`. Use hex colors only for
  identity accents such as the sender palette. `src/style-hc.css` replaces each
  of these under high contrast.
- The theme sets structural values CSS can't reach: avatar and icon sizes,
  gutter width, line length, and the default density and message style. See
  `ThemeMetrics` in `src/appearance/theme.rs`. There's one theme, `gnome`.
- Skins refine the theme. They're `breve` (the default), `gnome` (stock
  libadwaita) and `aero`. Every skin except `gnome` is CSS in `src/skins/` plus
  one registry row, with no widget code. A stored `soft` loads as `gnome`, and
  `terminal` as `breve`. A skin with more depth can bring its own dark palette, as
  `aero-dark.css` does.
- Skins can target these hooks: `room-header` on a conversation's header,
  `room-info` on the info line below it, and `action-search`, `action-panel`,
  `action-new`, `action-requests`, `action-emoji`, `action-attach`,
  `action-format` and `action-mentions` on the buttons of those names. Skins
  don't style window title bars.
- Message styles are `rows`, `warm` (a color per sender), `bubbles` and `irc`.
  Density is dense, compact or comfortable. Each room has its own text zoom.
- Accessibility is part of the look. The app follows the system's reduced
  motion, high contrast, accent and text scale settings live. Every part of the
  window can be reached from the keyboard, and `Ctrl+?` lists the shortcuts.
  No screen reader session is on record yet. See
  [docs/a11y/AUDIT.md](docs/a11y/AUDIT.md). Icon-only controls have
  an accessible label.

## Architecture

The code is layered, and lower layers never depend on the UI.

1. `src/matrix/` is a thin layer over `matrix-rust-sdk`: session, sync,
   timeline, threads, members, spaces, search, encryption, verification and
   notifications. It exposes commands and streams shaped for the app. Use an
   SDK API wherever one exists, and don't reimplement what the SDK provides.
   Optional endpoints go through `matrix::support` first, so a homeserver that
   doesn't support one isn't asked again.
2. `src/models/` holds the GObject stores and view models that follow SDK
   streams: timeline rows, the buddy list, rooms, members and threads. It also
   converts HTML to Pango markup and handles avatar media. It depends on
   `matrix/` and never on widgets.
3. Widgets are GTK4 composite templates: a `.blp` file plus its Rust code.
   They live in `chat`, `roster`, `chat_window`, `room_tab`, `window`,
   `preferences`, `members`, `onboarding` and the other feature directories.
   `appearance` owns the theme layer and style providers. `application` owns
   actions, shortcuts and the shortcuts window.
4. Shared code lives in four directories:
   - `support/`: helpers with no product meaning, such as the runtime,
     platform, time, files and small shared widgets.
   - `domain/`: product rules with no widgets.
   - `dialogs/`: dialogs and secondary windows.
   - `shell/`: what surrounds the windows, such as sign-in, the tray and
     sounds.

A file used by only one feature goes in that feature's directory. The `.blp`
files stay flat in `src/`.

By default, one window shows the buddy list with the open rooms beside it as
`Adw.TabView` tabs. The Classic layout has a buddy list window plus a chat
window for each room or direct message. Window geometry and tabs never depend
on sync or SDK state.

## Stack and build

- Rust with `gtk4-rs` 0.11 and `libadwaita` 0.9 at `v1_8`, so the code needs
  GNOME 49 or later. The Flatpak manifest uses the GNOME 51 runtime. Blueprint
  compiles each `.blp` file to `.ui`.
- `matrix-rust-sdk` and `matrix-sdk-ui` handle sync, end-to-end encryption,
  cross-signing and SAS verification. Don't write your own protocol or
  cryptography code.
- meson drives cargo, blueprint, gresources and the Flatpak. It generates
  `src/config.rs` from `src/config.rs.in`, so run `just build` once before a
  bare `cargo build`.
- The Flatpak is the supported release. Building from source and the test
  AppImage (`build-aux/appimage`) also work.
- The license is AGPL-3.0-or-later. The repository is REUSE compliant. Every
  file has an SPDX tag, in its own header or in `REUSE.toml`. Rust files under
  `src/` have no header and take theirs from `REUSE.toml`.
- The app ID is `io.github.ceearrbee.Breve` and the binary is `breve`. The ID
  lives in two places: `base_id` in `meson.build`, and `src/config.rs.in`.

Breve is a new project on the same stack as
[Fractal](https://gitlab.gnome.org/GNOME/fractal), not a fork of it. Fractal is
a good reference for SDK, encryption and Flatpak code.

## Commands

[TOOLING.md](TOOLING.md) lists every tool and check.

```sh
just build           # meson setup and compile
just run             # build and start the app
just check           # every check: fmt, clippy, ratchet, tests, lint-extra, typos, REUSE, deny, machete, wording
just ste             # filler, Latin abbreviations and British spelling
just validate        # meson test: desktop file, metainfo, schema, blueprint
just coverage        # cargo-llvm-cov
just flatpak         # build and install the Flatpak
just changelog       # write the metainfo releases from CHANGELOG.md
just hooks           # install the git hooks
just strings         # po/review.po: every string, for a PO editor
just strings-apply   # write po/review.po edits back into the code
just help-export     # help/edit/*.md: every help page as Markdown
just help-apply      # write help/edit/*.md back to help/C/
just help-figures    # draw the manual's pictures
```

Always use `just run` instead of the binary. Without it the GSettings schema
isn't found and settings have no effect.

## Translations

The interface is English only, but the strings are extracted for translation.
`po/POTFILES.in` lists every source file with translatable strings, and a test
fails if one is missing. `po/LINGUAS` is empty.

- Wrap every user-visible string in `gettext`, or `N_` if it's translated
  later. Use `ngettext` for counts.
- Add a `// Translators:` comment above strings that need context.
- To add a language, add its code to `po/LINGUAS` and add `po/<code>.po`. In
  the same change, switch the help to `gnome.yelp()` in `help/meson.build`.

## Protocol exceptions

Breve uses the stable Matrix protocol, with the exceptions below. These use a
proposal (MSC) that isn't in a spec release yet, or a name only Element uses. Each stays an
exception until its MSC is in a spec release and in a `matrix-rust-sdk` release
without an unstable flag. Then it moves to the stable form.

| Feature | Protocol | Why it stays |
|---|---|---|
| Link a New Device | MSC4108 rendezvous | Element X uses it to sign in new devices. |
| Send Later | MSC4140 delayed events | The MSC is merged. Only the spec release is missing. |
| Ringing and Decline | MSC4075, MSC4310 | Element Call rings in this form. |
| Status line | MSC4426 `m.status` (SDK feature `unstable-msc4426`) | Classic presence is off on many homeservers. |
| Sticker packs Breve writes | MSC2545 as `im.ponies.*` | Other clients only read this form. Breve also reads the stable `m.image_pack`. |
| Bans that delete messages | MSC4293 | Homeservers without support ignore it, and Breve deletes the messages itself. |
| Voice messages | MSC3245, MSC1767 | Every client that plays voice messages reads this form. |
| Polls | MSC3381, unstable form | Other clients send this form. Breve also reads and counts the stable form. |
| Widgets | MSC2762, MSC2873, `im.vector.modular.widgets`, `io.element.widgets.layout`, SDK feature `experimental-widgets` | Widgets have no stable form yet. |
| Extended profile fields | MSC4133 behind `uk.tcpip.msc4133` | MSC4133 is in Matrix 1.16, but some homeservers only advertise the unstable flag. |
| Sync | MSC4186 simplified sliding sync, through the SDK's `SyncService` | Breve and Element X only use this sync, so the homeserver must support it. |
| A device that keeps keys while you're away | MSC3814 dehydrated devices | Messages that arrive while none of your devices is running can be decrypted later. |
| Following threads | MSC4306 behind `org.matrix.msc4306` | Breve asks the homeserver first and only shows Follow if it advertises the flag. |
| Recent emoji | `io.element.recent_emoji` account data | Element keeps the list in this form, so it follows you between the two. |
| Link previews per room | `org.matrix.room.preview_urls` account data | Element writes this form, and the setting follows you between the two. |
| Read only | MSC4095, MSC2346, MSC4284, the other `io.element.*` names | Breve reads what other clients send but sends none of it. |

Other features that need an unstable protocol are not on `main`. They
return when the protocol is in a Matrix release and in a released SDK.

## AI assistance

Most of Breve's code is written with an AI coding assistant (Claude), under the
author's direction and review. The `lint-extra` and `ratchet` checks in
[TOOLING.md](TOOLING.md) keep that code bounded and plain. Contributions are
held to the same checks and review however they were written.

## Comments

Comments are for developers who read Rust. Write short, plain technical
English.

- Comment on a reason, an invariant or a protocol fact the code can't show.
  Don't repeat the name or the signature.
- Give a module a `//!` header when its name doesn't explain its purpose.
- Name an MSC once, where the code first uses it.
- Use the usual Rust and Matrix words: timeline, user, avatar, room, event.
  Screen readers and read receipts keep their names.
- Name a test in 2 to 6 words, behavior first, with no leading article
  (`stale_pack_refresh_ignored`).
- Test fixtures use `@alice:example.org`, `@bob:example.org` and
  `!room:example.org`, unless the SDK's mock client needs its own IDs.

## Security and conduct

Report security problems privately, as described in [SECURITY.md](SECURITY.md).
The [code of conduct](CODE_OF_CONDUCT.md) applies everywhere people work on
Breve.

## Rules for a change

- Keep the GNOME look and the dense, multi-window layout.
- Prefer an established crate over your own code, and an SDK API over a new
  implementation.
- Write a failing test first. Move logic out of widgets into pure functions and
  test it there. Test failure paths and edge cases.
- Keep files under 1000 lines and functions under 120 lines. Split a growing
  widget into a directory module, as `src/matrix/` and `src/models/` do.
  `just lint-extra` checks this, along with dead code and deep nesting.
- Keep comments short and technical. See [Comments](#comments).
- Production code contains no deployment URLs. Use `crate::config` or the
  environment.
- Secrets go in the keyring. Logs never contain message text or credentials.
- Make each commit one logical change, and run `just check` before calling a
  change done. Subjects follow `type(scope): summary`.
- For a new feature, add a line to the newest release in `CHANGELOG.md` and
  run `just changelog`. If the feature belongs in About's feature list, add it
  to `FEATURES.md` too. Bug fixes need neither.
- Keep the documents accurate. Describe what the code does, and record gaps
  under Known limitations in `help/C/troubleshooting.page`.
