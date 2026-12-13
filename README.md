<!--
SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Breve

A Instant messenger for Matrix!!

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="data/screenshots/conversation-dark.png">
  <img alt="The buddy list of Breve beside a conversation, in one window" src="data/screenshots/conversation-light.png">
</picture>

Breve is a Matrix client for the GNOME desktop, built with GTK 4, libadwaita
and [matrix-rust-sdk](https://github.com/matrix-org/matrix-rust-sdk). It's laid
out like the classic instant messengers: a buddy list, a window or tab for each
conversation, and dense, colorful rows. Use one window or many, with or without
tabs.

Breve is in *active development*. It began as an experiment in accessibility and usability,
combining older design aesthetics with modern sensibilities. For more information, please
refer to [CONTRIBUTING.md](CONTRIBUTING.md#ai-assistance).

_Please note, that while Breve has been in development since early 2026, and in active
use for most of that time - it is still a work in progress!_

## Features

- End-to-end encryption, key backup, a recovery key, and device verification
  by emoji or by a QR code that the other device scans
- Threads, replies, reactions, edits, polls, pins, search and jump to date
- A buddy list with favorites, direct messages, rooms and spaces
- Four layouts, from a single window to one window per conversation
- Emoji, GIFs, stickers, voice messages, and a picture and video viewer
- Moderation with reasons, power levels and ban lists
- Skins, message styles and density, and the desktop's dark, accent,
  high-contrast and reduced-motion settings
- A full manual inside the app (`F1`) and every shortcut on `Ctrl+?`

[FEATURES.md](FEATURES.md) has the full list and [CHANGELOG.md](CHANGELOG.md)
what each release adds.

## Requirements

- A homeserver with simplified sliding sync (MSC4186), such as current Synapse
  or matrix.org.
- For GIF search, a KLIPY or GIPHY API key. A build can include one, or add
  your own on the Privacy and Network page in Settings.

## Install

Breve isn't on Flathub. Install the Flatpak from the Breve repository, which
updates it with your other apps:

```sh
flatpak install --user https://breve.im/breve.flatpakref
```

Or build and install the Flatpak from this repository (needs flatpak-builder
and network access):

```sh
just flatpak
```

`just appimage` builds a test AppImage in a podman container. It runs on older
distributions and needs FUSE.
See [build-aux/appimage/README.md](build-aux/appimage/README.md).

## Build from source

You need meson, just, Rust, blueprint-compiler, gettext, cmake and perl, plus
the development files of gtk4 (4.20 or later), libadwaita-1 (1.8 or later),
gtksourceview-5, libspelling-1, gstreamer-1.0, fontconfig and, on Linux,
libseccomp.

```sh
just build
just run
```

Start Breve with `just run`. It sets the settings schema path, and without it
settings don't work. [CONTRIBUTING.md](CONTRIBUTING.md) explains the code and
[TOOLING.md](TOOLING.md) the checks.

## Help

- Ask in [#breve:mozilla.org](https://matrix.to/#/%23breve:mozilla.org).
- Report bugs on the [issue tracker](https://github.com/ceearrbee/Breve/issues),
  and attach the diagnostics from the Advanced page in Settings.
- Report security problems privately. See [SECURITY.md](SECURITY.md).
- The manual's Privacy and Troubleshooting pages say what Breve sends where
  and list its known limitations.

## License

[AGPL-3.0-or-later](LICENSES/AGPL-3.0-or-later.txt). The repository is
[REUSE](https://reuse.software) compliant. Credits and the licenses of the
projects Breve uses are in [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES).
