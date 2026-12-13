<!--
SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Quality tooling

Every check is an external, deterministic tool. They run in three places: the
git hooks, `just check` on demand (plus `just validate` or `meson test` for the
GNOME data files), and CI.

- Every workflow runs only by hand (`gh workflow run NAME.yml`). Nothing runs
  on a push or on a schedule.
- `.github/workflows/ci.yml` runs `just check` and `just validate` under Xvfb
  on Fedora 43. `just ci-local` runs the same steps in a local container.
- `.github/workflows/nightly.yml` (Extra checks) builds the Flatpak with no
  network for cargo, so a `cargo-sources.json` that fell behind `Cargo.lock`
  fails there instead of at release time. It runs clippy of the newest stable,
  and the tests against a real Synapse (`src/matrix/integration_tests.rs`: a
  message, a removed reaction, seen pins, and an idle session's request budget
  measured through a counting proxy).
- `just integration` does the same locally, with Synapse in a container
  (`build-aux/integration-homeserver.sh`). Without `BREVE_TEST_HOMESERVER`,
  these tests pass immediately.

`just hooks` installs three hooks from `.pre-commit-config.yaml`:

| Hook | Runs | Why here |
|------|------|----------|
| pre-commit | whitespace, merge markers, private keys, large files, typos, REUSE, aislop (`just lint-extra`), rustfmt, clippy | fast, and only on staged files |
| commit-msg | subject must be `type(scope): summary` (merges, reverts and fixups keep git's subject) | keeps the history readable as one list |
| pre-push | `just test` (nextest, including the style checks), `just ratchet` and `just audit` | too slow for every commit |

A fresh checkout has no hooks. `.git/hooks` only holds git's samples until
someone runs `just hooks`, so until then only a manual `just check` runs
anything. `pre-commit` refuses to install while `core.hooksPath` is set at any
level, which editors and dotfile setups often do account-wide. `just hooks`
leaves that setting alone. If the shared hooks end in `run-local-hook`, they
already run `.git/hooks`, so `just hooks` installs the checks there and touches
nothing else. Otherwise it chains each shared hook into `.git/hooks`, so the
shared hook runs first, and sets `core.hooksPath` for this checkout only.

## Checks

| Tool | Checks | Config | Runner |
|------|--------|--------|--------|
| rustfmt | formatting | `rustfmt.toml` | `just fmt-check`, pre-commit |
| clippy (`-D warnings`, pedantic, `cognitive_complexity`, `too_many_lines`) | simple, idiomatic, unclever code | `[lints]` in `Cargo.toml` | `just clippy`, pre-commit |
| cargo-nextest | tests | `.config/nextest.toml` | `just test` |
| cargo-llvm-cov | coverage | none | `just coverage` |
| cargo-deny | advisories, license policy, source bans | `deny.toml` | `just audit` |
| cargo-machete | unused dependencies | none | `just audit` |
| ratchet | counts of risk patterns (unwrap, panics, clones, strong captures) and writing patterns may not rise | `tools/audit-baseline.txt`, `tools/audit-telemetry.sh` | `just ratchet`, pre-push |
| wording-check | each wording set in `po/wording/*.po` (the Classic, Slack and Discord words) is complete and current against `po/breve.pot` | `po/wording/` | `just wording-check` |
| aislop | function and file length, deep nesting, parameter count, repeated blocks, TODO stubs, `unwrap` outside tests, thin wrappers, narrative comments. A smoke test also keeps every source file under 1,000 lines | `.aislop/config.yml` | `just lint-extra`, pre-commit |
| typos | spelling | `typos.toml` | `just typos`, pre-commit |
| REUSE | an SPDX tag for every file, in its header or in `REUSE.toml` (all of `src/**/*.rs`) | `REUSE.toml`, `LICENSES/` | `just reuse`, pre-commit |
| EditorConfig | whitespace and line endings | `.editorconfig` | editor, pre-commit |
| blueprint-compiler | `.blp` files compile | `src/meson.build` | `just build`, `just validate` |
| appstreamcli validate | metainfo | `data/meson.build` | `just validate` |
| desktop-file-validate | `.desktop` file | `data/meson.build` | `just validate` |
| glib-compile-schemas | GSettings schema | `data/meson.build` | `just validate` |
| flatpak-builder-lint | manifest, AppStream and Flatpak rules | none | manual |

## Required tools

System: `meson`, `ninja`, `cargo` and `rustc` (with `rustfmt`, `clippy` and
`llvm-tools-preview` from `rust-toolchain.toml`), `gtk4` and `libadwaita`
development libraries, `webkitgtk6.0` development libraries (for embedded video
players, feature `web-embed`. `just check` builds all features, and meson turns
it on when it finds WebKitGTK), `blueprint-compiler`, `glib-compile-schemas`,
`desktop-file-validate`, `appstreamcli`, `flatpak` and `flatpak-builder`,
`just`, `node` and `npx` (for `aislop`), and `hugo` and `yelp-tools` (for News
and the manual on the website, `just site`).

Cargo subcommands: `cargo install cargo-nextest cargo-llvm-cov cargo-deny cargo-machete`.

Python tools: `pipx install pre-commit reuse typos` (or `cargo install typos-cli`).

The Flatpak builds without network access. `build-aux/flatpak/cargo-sources.json`
lists every crate in `Cargo.lock`, and `tests/flatpak.rs` fails if they differ.
Regenerate it with `just flatpak-sources`, which runs
`flatpak-cargo-generator.py` from
[flatpak-builder-tools](https://github.com/flatpak/flatpak-builder-tools) using
a python3 with `aiohttp` and `tomlkit`. `just flatpak` builds the working tree,
minus folders listed in `.gitignore`. Inside a toolbox or distrobox, it also
installs the build on the host through `build-aux/flatpak/install-on-host.sh`,
because the host desktop only shows the host's Flatpak installs.

First-time setup:

```sh
just hooks                # install the pre-commit, commit-msg and pre-push hooks
just check                # run everything once
```

Three more housekeeping recipes:

```sh
just release 0.2.0  "One line on what this release is."   # bump the version, open a changelog section
just changelog                                            # metainfo releases from CHANGELOG.md
just prune                                                # delete all build output
```

`just build`, plain cargo, and the tools in `tools/` and `crates/` share one
target directory, `target/`, so `just build` and `just check` compile each
dependency once. The AppImage container keeps its own.

Every build recipe first runs `build-aux/sweep.sh`, which keeps the tree clean.
Cargo names this crate's binaries anew for each lock file or toolchain change
and never deletes the old ones. The sweep deletes:

- this crate's files that are at least three days old, beyond the newest 60 per
  directory, in `target/` and in the AppImage build
- unused target directories: `_build/target`, `tools/strings/target` and
  `crates/ste/target`
- incremental caches at least three days old
- build directories of failed Flatpak builds, after a day
- all but the newest three `just dist` bundles per architecture
- if `cargo-sweep` is installed (`cargo install cargo-sweep`), dependency
  builds unused for 14 days and builds for toolchains rustup no longer has

The Flatpak build deletes its build directories and keeps one commit in
`_flatpak-repo`. The AppImage build deletes its stage and AppDir once the
AppImage is written.

`just release` bumps `meson.build` and `Cargo.toml`, sets the tag in the
release Flatpak manifest, drops the old commit pin with `pin.py`, opens a
dated section in `CHANGELOG.md`, and runs `just changelog`. Once the tag is
in the public repository, `just release-pin X.Y.Z` pins its commit.
`CHANGELOG.md` is the single record of each release. Edit it by hand, then run
`just changelog` to write the metainfo's `<release>` blocks. A test fails while
the two differ. `Cargo.lock` follows on the next build.
`tests/smoke.rs::every_file_states_the_same_version` checks that `meson.build`,
`Cargo.toml` and the metainfo agree.

To publish, push the tag, then run `gh workflow run release.yml -f tag=vX.Y.Z`.
It builds the Flatpak and the AppImage for x86_64 and aarch64, signs
`SHA256SUMS` with a subkey of `site/breve.asc`, attests the files and creates
the release with `build-aux/publish.sh`. The release starts as a draft; add
`-f draft=false` to publish it and redeploy breve.im, whose `/repo/` is a
signed Flatpak repository of that release (`breve.flatpakref`). The secrets
live in the `release` environment of the repository. `just publish` uploads
`just dist` output from this machine instead, with no attestation and no
Flatpak repository; the next Pages deploy then fails, because it needs the
repository of the latest release.

## Builds for testers

`just dist` builds the Flatpak and the AppImage for handing to testers. It puts
them in `_dist/<version>-<commit>/` with a SHA-256 sum for each file and an
`INSTALL.txt` explaining how to install them. The Flatpak is a single bundle
file, and Flatpak fetches the GNOME 51 runtime for it from Flathub. Both files
include the sealed GIF keys from `.klipy` and `.giphy`.

`just appimage-smoke` starts the AppImage on Ubuntu 22.04 and 24.04.

`BREVE_BAKE_GIF_KEYS=1 just build` (or `just appimage`) bakes the GIF keys from
`KLIPY_API_KEY` and `GIPHY_API_KEY`, or from the files `.klipy` and `.giphy`,
into the binary. The keys are sealed against `strings` but aren't secret:
anyone with the binary can read them. `just gif-keys-check <binary>` confirms
that no plain copy is in a binary.

## Reviewing strings

The strings stay in the code, but you can read and edit all of them in one
file. This needs `msgen` from `gettext`.

```sh
just strings              # write po/review.po from the current tree
just strings-apply        # write your edits into the tree, then start a new review
```

In `po/review.po`, each string is its own English translation. Open the file in
a PO editor such as Poedit, Lokalize or GNOME Translation Editor, and edit the
translation, not the source text. Each entry lists where the string is used.

`just strings-apply` writes each changed string everywhere it's used: Rust
`gettext` calls, Blueprint `_()`, the desktop entry and the metainfo. Long Rust
strings wrap the way `rustfmt` expects. The tool refuses edits that add or
remove a `{placeholder}`. It reports any place that no longer has the old text,
and leaves that place alone. After applying, run `just ste` and `just check`.
`just strings` won't overwrite a review with unapplied edits. The tool lives in
`tools/strings`.

### The string editor

`just strings-edit` opens the same review in its own window. It writes the same
`po/review.po`, so you can use it and a PO editor on one review.

- The list on the left shows every string. Search by text, file or note, and
  use the Show menu to see only edited strings, unsaved strings, or strings
  with errors.
- A string's page shows the source text and an edit field, along with the
  checks and every place the string is used, with surrounding lines. The open
  button opens the file at that line, in Emacs if `emacsclient` is on the path.
- Checks run as you type. Two errors block applying: a changed
  `{placeholder}` and a changed markup tag. These are warnings, which don't
  block it: a style finding, empty text, a lost mnemonic,
  changed leading or trailing space, or a word that `docs/ste/terms.md`
  replaces. The checks share their code with `just ste`, in `crates/ste`.
  Warnings show in the list, in the count, and under Show, "With warnings".
- Applied edits go into `docs/ste/canonical.txt`, the list of canonical
  strings. Neither the check nor the editor flags a canonical string, because a
  person wrote it on purpose. Applying commits the list along with the edits.
  To check a string again, delete its line.
- The editor saves one second after the last keystroke. Ctrl+R reloads
  `po/review.po`. If another program changes the file while no edit is
  pending, the editor reloads it automatically.
- The bar at the bottom shows what the editor is doing: picks from Breve, the
  Preview Breve (with Stop), the running task and its time, and the last
  result. Errors stay until you close them. Output (Ctrl+O) shows each
  command's output. Ctrl+? shows the shortcuts.
- **Preview** (Ctrl+P) compiles the review into `_build/dev-locale` and starts
  the `_build` Breve with it. No source file changes. Breve reads its text when
  it builds a widget, so a preview restarts Breve. Quit any other Breve first,
  because two can't share one store.
- In a Breve started by Preview, Ctrl+Shift+click any text to jump to its
  string in the editor. Names and messages are data, not strings, and the
  editor says so.
- **Apply** (Ctrl+Enter) first lists the edits. Write Edits runs
  `just strings-apply` and shows its output live. The dialog then shows the
  diff of the changed files, and Commit commits them. On `main`, it creates a
  branch first. The dialog stays open while a step runs, and at the end names
  the commit and branch. An edit with an error stops the apply.

A commit can move strings to other lines, so on startup the editor rewrites an
edit-free review from the tree. The picker and the preview catalog are in
`src/support/string_pick.rs`, and only exist in development builds (feature
`string-pick`).

## Memory use in release builds

The default profile is a release build with thin LTO, so one rustc process
optimizes the whole dependency graph. It used 5.4G at four jobs and 11.1G at
twenty-four on a 30G desktop, and cargo gives it the full jobserver. If a
browser holds the rest of the memory, the kernel kills rustc, and after twenty
minutes cargo only shows `(signal: 9, SIGKILL: kill)`.

`build-aux/build-jobs.sh` reads `MemAvailable` and prints how many jobs fit.
`build-aux/cargo.sh` exports that count for every release build and logs it.
If there isn't enough memory for even one job, the script warns and carries on.
To set the count yourself:

```sh
BREVE_BUILD_JOBS=1 just build      # or `just appimage`, or `just flatpak`
```

Development builds aren't affected. Every `just` recipe builds that profile,
because `profile := "development"` is set at the top of the `justfile`. It
produces an unoptimized debug binary without LTO that loads the gresource,
GSettings schema and fonts from the build tree, so `just run` needs no
`meson install`. Under `default`, the binary reads the installed prefix, and an
uninstalled run stops at a gresource it can't open. To get a release build on
this machine:

```sh
just profile=default build
```

## Editing the help

The help pages in `help/C/` are Mallard. Both the app's manual and the system
help viewer read them. To edit them as plain Markdown:

1. Run `just help-export`. It writes each page to `help/edit/<page>.md`. The
   folder isn't tracked by git.
2. Edit the files in any editor. For a new page, add a new file with the front
   matter of an existing one. The syntax is described at the top of
   `tools/strings/src/help/markdown.rs`.
3. Run `just help-apply`. It writes each file back to `help/C/`, lists new
   pages in `help/meson.build` and `src/manual/pages.rs`, and checks that the
   pages parse, their links resolve, and their text passes the style check.
4. Run `just build` to see the pages in the app.

`just help-export` refuses to run while `help/edit/` has unapplied edits, so
edits are never overwritten.

A picture is `![alt text](figures/name.png)` in Markdown and `<media>` in
Mallard. The app draws each picture from the tour's examples, with sample
people:

1. Add a row for the picture to `FIGURES` in `src/manual/figures.rs`.
2. Run `just help-figures`. It writes the light version to `help/C/figures/`
   and the dark one to `help/C/figures/dark/`, each at double size so they're
   sharp at scale 2. The manual shows them at half their pixel size.
3. Add both to `src/breve.gresource.xml` and run `just build`.

A test fails if a page names a picture that isn't drawn, isn't on disk or isn't
in the bundle, or if a picture has no alt text or no page. Buddy list rows age
with the clock, so a second run produces slightly different files. Commit the
pictures only when a page or widget changed.
