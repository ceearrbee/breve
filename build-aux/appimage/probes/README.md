<!--
SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Probes of the AppImage

These files test the AppImage. None of them is part of the AppImage.
`smoke.sh` uses them.

| File | Use |
|---|---|
| `probe.c` | One program (`desktopprobe`) with six commands: `pictures`, `spell`, `fonts`, `sound`, `settings` and `launch`. Each command prints lines that `smoke.sh` reads. |
| `fixtures.sh` | Makes one small picture of each format that glycin decodes. The build host runs it. No picture is in the repository. |
| `no-userns.seccomp.json` | A seccomp profile for podman. It refuses the user namespace, so bubblewrap fails as on a kernel that forbids it. |

`build.sh` compiles `probe.c` and runs `fixtures.sh`. The output is in
`_appimage/probes/`. `smoke.sh` extracts the AppImage in a container, puts
`desktopprobe` in a copy of the AppDir (`shared/bin` and a hard link of `sharun`
in `bin`), and runs `AppRun desktopprobe <command>`. Then the probe runs through
the bundled libraries, as Breve does.

To run one command by hand, copy the probe in the same way, and set `APPDIR` to
the copy. Set `PROBE_LOADERS=1` for `pictures`, to see whether each glycin loader
runs in a sandbox. Use `RUST_LOG=glycin=trace` to see the `bwrap` command line
that glycin builds.
