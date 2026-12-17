# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# One-command task runner. `just check` runs every gate and is what CI calls.

set shell := ["bash", "-euo", "pipefail", "-c"]

build_dir := "_build"
app_id := "io.github.ceearrbee.Breve"
# The meson profile of a local build. `development` points the binary at the gresource, the
# GSettings schema and the fonts in the build tree, so `just run` works without `meson install`.
# Under `default` the binary reads the installed prefix, so an uninstalled run stops at "Failed to
# open file /usr/local/share/breve/breve.gresource". Override it for a release-shaped local build:
# `just profile=default build`.
profile := "development"
# `BREVE_BAKE_GIF_KEYS=1 just build` bakes in the GIF keys from the environment or from `.klipy` and
# `.giphy`, sealed (see build.rs). It is always passed, so an older build dir can't keep a bake that
# the shell no longer asks for.
bake_gif_keys := if env_var_or_default("BREVE_BAKE_GIF_KEYS", "0") == "1" { "true" } else { "false" }
# A plain cargo (clippy, nextest) sees the value that meson gives. Otherwise build.rs would run
# again and Breve would recompile on every switch between `just build` and `just check`.
export BREVE_BAKE_GIF_KEYS := if bake_gif_keys == "true" { "1" } else { "0" }
# sccache, where installed, keeps the compiled crates for every worktree, so a second checkout
# compiles only Breve. Empty means no wrapper.
export RUSTC_WRAPPER := env_var_or_default("RUSTC_WRAPPER", `command -v sccache || true`)

# List available recipes.
default:
    @just --list

# Configure the meson build (idempotent).
# Stop before a build that won't fit on the disk. A link on a full disk fails with SIGBUS, which
# looks like a compiler fault but isn't one.
disk:
    @bash build-aux/sweep.sh
    @bash build-aux/disk-guard.sh

setup: disk stamp
    test -d {{build_dir}} \
        && meson setup --reconfigure {{build_dir}} -Dprofile={{profile}} -Dbake-gif-keys={{bake_gif_keys}} \
        || meson setup {{build_dir}} -Dprofile={{profile}} -Dbake-gif-keys={{bake_gif_keys}}

# Compile via meson (drives cargo + blueprint + gresources).
build: setup
    meson compile -C {{build_dir}}

# Build and launch the app. Compile the GSettings schema into the build dir and
# point GSETTINGS_SCHEMA_DIR at it so preferences persist without `meson install`.
run: build install-dev-data
    glib-compile-schemas --targetdir={{build_dir}}/data data
    GSETTINGS_SCHEMA_DIR={{build_dir}}/data {{build_dir}}/src/breve

# Run the app under heaptrack, at release speed with the symbols kept, for a
# memory-attribution session. The recording lands in the repository root as
# `heaptrack.breve.<pid>.zst`; read it with `heaptrack -a <file>`.
heaptrack: build install-dev-data
    glib-compile-schemas --targetdir={{build_dir}}/data data
    cargo build --profile profiling
    GSETTINGS_SCHEMA_DIR={{build_dir}}/data heaptrack target/profiling/breve

# Install the desktop entry + app icon into the user data dir so GNOME can match
# the uninstalled dev window to an app id. Without this, alt-tab/overview show
# the raw `io.github…` id and a generic icon instead of "Breve" and our icon.
# Best-effort: the cache-refresh tools may be absent.
install-dev-data:
    mkdir -p "${XDG_DATA_HOME:-$HOME/.local/share}/applications" "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps"
    install -m644 data/{{app_id}}.desktop.in "${XDG_DATA_HOME:-$HOME/.local/share}/applications/{{app_id}}.desktop"
    install -m644 data/icons/hicolor/scalable/apps/{{app_id}}.svg "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/{{app_id}}.svg"
    -update-desktop-database "${XDG_DATA_HOME:-$HOME/.local/share}/applications" 2>/dev/null
    -gtk4-update-icon-cache -f -t "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor" 2>/dev/null

# Auto-format.
fmt:
    cargo fmt --all
    cargo fmt --all --manifest-path {{strings_manifest}}
    cargo fmt --manifest-path {{ste_manifest}}

# Individual gates

fmt-check:
    cargo fmt --all -- --check
    cargo fmt --all --manifest-path {{strings_manifest}} -- --check
    cargo fmt --manifest-path {{ste_manifest}} -- --check

clippy:
    cargo clippy --all-targets --all-features -- -D warnings
    cargo clippy --manifest-path {{strings_manifest}} --workspace --all-targets -- -D warnings
    cargo clippy --manifest-path {{ste_manifest}} --all-targets -- -D warnings

# A widget test that can't start GTK fails instead of skipping, so the gate never passes without a
# display. See `gtk_init_or_skip` in src/test_support.rs. Where there is deliberately no display,
# BREVE_REQUIRE_GTK=0 skips the tests, and each skip says so.
require_gtk := env_var_or_default("BREVE_REQUIRE_GTK", "1")
# Tests run on a private X server: windows on the live Wayland session start an IBus
# loop in gnome-shell that lags the whole desktop. The default 640x480 screen
# clamps the test windows, so the screen matches the picture recipes.
# -noreset: Xvfb resets when its last client leaves, and a test that connects
# during the reset gets ECONNRESET and no display.
# Tests hold about 1 GB each: cap their memory so a runaway run OOMs inside its own
# scope instead of freezing the desktop, and skip core dumps of crashed tests.
memcap := `systemd-run --user --scope -q --collect true 2> /dev/null && echo "systemd-run --user --scope -q --collect -p MemoryMax=12G -p MemorySwapMax=1G" || true` + " prlimit --core=0 --"
headless := "GDK_BACKEND=x11 WAYLAND_DISPLAY= " + memcap + " xvfb-run -a -s '-screen 0 1920x1200x24 -noreset' " + `command -v dbus-run-session > /dev/null && echo "dbus-run-session --" || true`

# Widget tests load the bundle and the schemas from the build dir; a bundle older than a
# template makes them skip, or fail under BREVE_REQUIRE_GTK=1.
resources:
    @test -d {{build_dir}} || just setup
    meson compile -C {{build_dir}} breve_gresource gschemas-compiled

test: test-app test-tools

# Tests for the strings and STE tools. They need no meson build dir.
test-tools:
    {{headless}} cargo nextest run --manifest-path {{strings_manifest}} --workspace
    {{headless}} cargo nextest run --manifest-path {{ste_manifest}}

test-app: resources
    BREVE_REQUIRE_GTK={{require_gtk}} {{headless}} cargo nextest run --all-features

coverage: resources
    {{headless}} cargo llvm-cov nextest --all-features --lcov --output-path lcov.info

# Sample a running Breve every minute: memory, open files and log size. Stop it with Ctrl+C.
soak pid log_dir:
    build-aux/soak.sh "{{pid}}" "{{log_dir}}" | tee soak.tsv

# The tests against a real homeserver (src/matrix/integration_tests.rs), using a Synapse container
# (podman or docker) on localhost:8008. The container is removed after the run, including after a
# failure. `just test` runs the same tests, which pass immediately without a homeserver.
integration:
    build-aux/integration-homeserver.sh start || { build-aux/integration-homeserver.sh stop; exit 1; }
    BREVE_TEST_HOMESERVER=http://localhost:8008 {{headless}} cargo nextest run --all-features -E 'test(/integration_/)'; \
        status=$?; build-aux/integration-homeserver.sh stop; exit $status

# Dependency advisories, licenses, and unused-dependency check. The tools find the root deny.toml
# by walking up; `--config` changed place in cargo-deny 0.22, so no version needs it.
audit:
    cargo deny check
    cargo deny --manifest-path tools/strings/Cargo.toml check
    cargo deny --manifest-path crates/ste/Cargo.toml check
    cargo machete

# Structure and comment lint: function length, nesting, dead code, stubs,
# duplicate helpers and narrative comments (see .aislop/config.yml).
# Fail when a counted risk pattern grows: unwrap, panics, strong captures, shared locks, ignored
# results, std::fs in widgets, unsafe without SAFETY; long or article-led test names, audit IDs in
# test names, odd words in fn names, doc comments (production code); writing tells (all of src/).
# When a count falls, write the new floor with `just ratchet-lower`.
ratchet:
    #!/usr/bin/env bash
    set -euo pipefail
    tools/audit-telemetry.sh --counts | awk -F'\t' '
        NR == FNR { base[$1] = $2; next }
        !($1 in base) { printf "ratchet: %s has no baseline\n", $1; bad = 1; next }
        $2 > base[$1] { printf "ratchet: %s rose from %d to %d\n", $1, base[$1], $2; bad = 1 }
        $2 < base[$1] { printf "ratchet: %s fell from %d to %d (just ratchet-lower)\n", $1, base[$1], $2 }
        END { exit bad }' tools/audit-baseline.txt -

ratchet-lower:
    tools/audit-telemetry.sh --counts > tools/audit-baseline.txt

lint-extra:
    npx aislop@0.20.0 scan

typos:
    typos

# String review
# The strings stay in the code. `strings` writes `po/review.po`, where each
# string is its own English translation: edit the translations in a PO editor
# (Poedit, Lokalize, GNOME Translation Editor), then `strings-apply` writes each
# change into every place that holds it. See tools/strings.

strings_manifest := "tools/strings/Cargo.toml"
# The prose checks, shared by the prose gate and the string editor.
ste_manifest := "crates/ste/Cargo.toml"
strings_tool := "cargo run -q --manifest-path " + strings_manifest + " --"

# Write po/review.po from the current tree, with a `#.` note on each string saying where it appears.
# Strings are ordered oldest first, newest last. Refuses while the file holds unapplied edits, so a
# review is never overwritten.
strings: setup
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -f po/review.po ]; then
        status=0
        {{strings_tool}} pending po/review.po > /dev/null || status=$?
        if [ "$status" -ne 0 ]; then
            echo "po/review.po holds edits that are not applied." >&2
            echo "Run 'just strings-apply', or delete the file to start again." >&2
            exit 1
        fi
    fi
    meson compile -C {{build_dir}} breve-pot > /dev/null
    # xgettext finds no rule for the namespaced metainfo and takes all of it, the
    # release notes included. A second extraction under our own rules says what
    # is for translation, and the catalog keeps only that. See tools/strings.
    metainfo_pot=$(mktemp --suffix=.pot)
    site_pot=$(mktemp --suffix=.pot)
    site_xml=$(mktemp -d)
    trap 'rm -rf "$metainfo_pot" "$site_pot" "$site_xml"' EXIT
    xgettext --from-code=UTF-8 --its=po/its/breve-metainfo.its -o "$metainfo_pot" \
        data/{{app_id}}.metainfo.xml.in 2> /dev/null
    {{strings_tool}} prune po/breve.pot "$metainfo_pot"
    {{strings_tool}} check po/breve.pot
    # The text of the web site joins the review, not the catalog of the app. xgettext reads
    # ITS rules only in a file it takes for XML, so each page goes as a .xml copy, and the
    # references point back at the page.
    catalogs=(po/breve.pot)
    for page in site/*.html; do
        [ -e "$page" ] && cp "$page" "$site_xml/$(basename "$page" .html).xml"
    done
    if compgen -G "$site_xml/*.xml" > /dev/null; then
        (cd "$site_xml" && xgettext --from-code=UTF-8 --its={{justfile_directory()}}/po/its/breve-site.its \
            -o "$site_pot" ./*.xml)
        if [ -s "$site_pot" ]; then
            sed -i -E '/^#:/ s#(^|[ ])(\./)?([A-Za-z0-9_-]+)\.xml:#\1site/\3.html:#g' "$site_pot"
            catalogs+=("$site_pot")
        fi
    fi
    msgcat --use-first "${catalogs[@]}" \
        | msgen - \
        | sed -e 's/^"Language: \\n"$/"Language: en\\n"/' \
              -e 's/^"Plural-Forms: .*"$/"Plural-Forms: nplurals=2; plural=(n != 1);\\n"/' \
        > po/review.po
    {{strings_tool}} annotate po/review.po
    # The newest strings last: each entry takes the time of the last commit
    # that changed its line, and a line with no commit yet comes at the end.
    {{strings_tool}} order po/review.po
    echo "po/review.po: $(($(grep -c '^msgid ' po/review.po) - 1)) strings. Edit the translations, then run 'just strings-apply'."

# Update the wording catalogs (po/wording/*.po) from the template. A text already there stays,
# because a person reviewed it; a new string gets a draft from the word map in tools/strings.
wording: setup
    meson compile -C {{build_dir}} breve-pot > /dev/null
    {{strings_tool}} wording po/breve.pot po/wording

# Each wording catalog against the template: no missing or stale entry, the same placeholders,
# and no Matrix word left.
# gettext before 1.0 (Fedora 43, the CI image) misses most Rust strings and keeps release notes
# marked translate="no", so its template can't be compared and the check skips.
wording-check: setup
    #!/usr/bin/env bash
    set -euo pipefail
    version="$(xgettext --version | sed -nE '1s/.* ([0-9]+)\.[0-9].*/\1/p')"
    if (( ${version:-0} < 1 )); then
        echo "wording-check: skipped, $(xgettext --version | head -1) is older than 1.0"
        exit 0
    fi
    meson compile -C {{build_dir}} breve-pot > /dev/null
    {{strings_tool}} wording-check po/breve.pot po/wording

# Regenerate THIRD-PARTY-NOTICES from Cargo.lock metadata.
notices:
    python3 build-aux/third-party-notices.py > THIRD-PARTY-NOTICES

# Write the edits from po/review.po into the tree, then start a fresh review.
strings-apply:
    {{strings_tool}} apply po/review.po
    cargo fmt --all
    just strings

# The string editor: each string with its checks and its places, a preview in
# Breve, and an apply that commits. See tools/strings/editor.
strings-edit:
    cargo run --manifest-path {{strings_manifest}} -p breve-strings-editor

# Open one surface of the Preview Breve (a window, a page, a menu) and print the texts it shows.
# Without an ID, list the surfaces. The editor must be running its Preview.
surface id="":
    cargo run -q --manifest-path {{strings_manifest}} -p breve-strings-editor -- {{ if id == "" { "--surfaces" } else { "--surface " + id } }}

# Write each help page as Markdown to help/edit/, to edit by hand. Refuses while help/edit/ holds
# unapplied edits, so an edit is never overwritten. The syntax is at the top of
# tools/strings/src/help/markdown.rs.
help-export:
    #!/usr/bin/env bash
    set -euo pipefail
    status=0
    {{strings_tool}} help-pending > /dev/null || status=$?
    if [ "$status" -ne 0 ]; then
        {{strings_tool}} help-pending || true
        echo "help/edit/ holds edits that are not applied." >&2
        echo "Run 'just help-apply', or delete help/edit/ to start again." >&2
        exit 1
    fi
    {{strings_tool}} help-export

# Write help/edit/*.md back to help/C/, list a new page for meson and the
# manual, then check the pages: they parse, their links go somewhere, and their
# words pass the prose checks. Run `just build` to see them in the app.
help-apply:
    {{strings_tool}} help-apply
    cargo fmt --all
    cargo test -q --test ste the_help_obeys_the_rules -- --nocapture
    just resources
    BREVE_REQUIRE_GTK={{require_gtk}} {{headless}} cargo nextest run --all-features -E 'test(manual::)'
    {{strings_tool}} help-export > /dev/null

# A page names a picture with <media>, and src/manual/figures.rs lists what
# draws each one. Run `just build` after this, so the bundle holds the new
# pictures.
#
# Draw the pictures of the manual, in light and in dark.
help-figures: resources
    BREVE_REQUIRE_GTK={{require_gtk}} BREVE_FIGURE_DIR={{justfile_directory()}}/help/C/figures {{headless}} cargo nextest run --all-features --run-ignored only -E 'test(render_the_manual_figures)'

# Draw the screenshots of the store page into data/screenshots/, in light and dark. The test reads
# the build's schema and keeps settings in memory only.
screenshots: build
    glib-compile-schemas --targetdir={{build_dir}}/data data
    GSETTINGS_SCHEMA_DIR={{build_dir}}/data BREVE_FIGURE_DIR={{justfile_directory()}}/data/screenshots {{headless}} cargo nextest run --all-features --run-ignored only -E 'test(render_the_store_screenshots)'

# Draw the pictures of the four layouts into src/pictures/, in light and dark,
# from the real windows. The welcome card and Settings show them.
layout-pictures: build
    glib-compile-schemas --targetdir={{build_dir}}/data data
    GSETTINGS_SCHEMA_DIR={{build_dir}}/data BREVE_FIGURE_DIR={{justfile_directory()}}/src/pictures {{headless}} cargo nextest run --all-features --run-ignored only -E 'test(render_the_layout_pictures)'

# Draw the tour window picture (light and dark) and region bounds into src/pictures/.
tour-picture: build
    glib-compile-schemas --targetdir={{build_dir}}/data data
    GSETTINGS_SCHEMA_DIR={{build_dir}}/data BREVE_FIGURE_DIR={{justfile_directory()}}/src/pictures {{headless}} cargo nextest run --all-features --run-ignored only -E 'test(render_the_tour_picture)'

# Copy only the site's inputs into DEST, a clone of github.com/ceearrbee/Breve; commit and push
# there, and its Pages workflow deploys breve.im.
site-export dest:
    sh build-aux/site-export.sh "{{dest}}"

# Assemble the web site into _site/: the pages from site/ and the pictures that the renderers draw.
# Fails on a local link that points to no file.
site:
    sh build-aux/site.sh "{{justfile_directory()}}/_site"

# Serve _site/ on http://127.0.0.1:8000 to read it in a browser.
site-serve: site
    python3 -m http.server --bind 127.0.0.1 --directory "{{justfile_directory()}}/_site" 8000

# Serve the web site on http://127.0.0.1:8000 while you edit it: the pages come from site/ with the
# edits from `just strings-edit` overlaid as you type, and a page reloads when it changes. `just
# strings-apply` writes the edits into the pages.
site-live port="8000":
    python3 build-aux/site-live.py {{port}}

# Serve News with drafts on http://127.0.0.1:1313/news/ while you write a post. A post is
# site/content/news/<name>/index.md; set `draft: false` to publish it. The icon and the
# pictures that build-aux/site.sh adds are missing here.
news-serve:
    hugo server --source site --buildDrafts --renderToMemory --bind 127.0.0.1 --port 1313 \
        --baseURL http://127.0.0.1:1313/ --appendPort=false

# Draw each redesigned window page and menu, light, dark and high contrast, into _build/redesign-pictures/.
redesign-pictures:
    #!/usr/bin/env bash
    set -euo pipefail
    CARGO_BUILD_JOBS=4 nice -n 19 ionice -c 3 just build
    glib-compile-schemas --targetdir={{build_dir}}/data data
    bus=()
    if command -v dbus-run-session > /dev/null; then bus=(dbus-run-session --); fi
    # The second pass sets the libadwaita debug switch that forces high contrast.
    for contrast in "" ADW_DEBUG_HIGH_CONTRAST=1; do
        env $contrast GSETTINGS_SCHEMA_DIR={{build_dir}}/data \
            BREVE_FIGURE_DIR={{justfile_directory()}}/{{build_dir}}/redesign-pictures \
            GDK_BACKEND=x11 WAYLAND_DISPLAY= CARGO_BUILD_JOBS=4 \
            {{memcap}} nice -n 19 ionice -c 3 xvfb-run -a -s "-screen 0 1920x1200x24 -noreset" "${bus[@]}" \
            cargo nextest run --all-features --run-ignored only \
            -E 'test(render_the_redesign_pictures)'
    done

# Draw the pictures of the web site into site/pictures/, in light and dark: the
# welcome card, the tour, the manual, the keys and a bigger interface size.
site-pictures:
    #!/usr/bin/env bash
    set -euo pipefail
    # A fresh build, so the resource bundle holds the current UI, at low priority with four jobs.
    CARGO_BUILD_JOBS=4 nice -n 19 ionice -c 3 just build
    glib-compile-schemas --targetdir={{build_dir}}/data data
    # Under Xvfb, so no window opens on the desktop or takes its keys, and at low priority with four
    # jobs, so the desktop stays responsive. Uses its own D-Bus session where dbus-run-session
    # exists.
    bus=()
    if command -v dbus-run-session > /dev/null; then bus=(dbus-run-session --); fi
    GSETTINGS_SCHEMA_DIR={{build_dir}}/data BREVE_FIGURE_DIR={{justfile_directory()}}/site/pictures \
        GDK_BACKEND=x11 WAYLAND_DISPLAY= CARGO_BUILD_JOBS=4 \
        {{memcap}} nice -n 19 ionice -c 3 xvfb-run -a -s "-screen 0 1920x1200x24 -noreset" "${bus[@]}" \
        cargo nextest run --all-features --run-ignored only -E 'test(render_the_site_pictures)'

# Render the two-minute introduction video off screen into breve-intro.mp4.
video output="breve-intro.mp4":
    #!/usr/bin/env bash
    set -euo pipefail
    CARGO_BUILD_JOBS=4 nice -n 19 ionice -c 3 just build
    glib-compile-schemas --targetdir={{build_dir}}/data data
    bus=()
    if command -v dbus-run-session > /dev/null; then bus=(dbus-run-session --); fi
    GSETTINGS_SCHEMA_DIR={{build_dir}}/data BREVE_VIDEO_PATH={{quote(output)}} \
        GDK_BACKEND=x11 WAYLAND_DISPLAY= CARGO_BUILD_JOBS=4 \
        {{memcap}} nice -n 19 ionice -c 3 xvfb-run -a -s "-screen 0 1920x1200x24 -noreset" "${bus[@]}" \
        cargo nextest run --all-features --run-ignored only -E 'test(render_the_intro_video)'

# List each control of a running Breve that a screen reader cannot name. Start
# it with `just run`, and open the part to check first.
a11y-walk:
    python3 -I build-aux/a11y-walk.py

# Prose report: every tier, with rule IDs. See docs/ste/STYLE.md.
ste:
    cargo test --test ste -- --nocapture --test-threads=1

# SPDX/AGPL license-header compliance.
reuse:
    reuse lint

# GNOME data validation (desktop/metainfo/schema/blueprint) via meson test.
validate: setup
    meson test -C {{build_dir}}

# Aggregate

# Fast inner-loop gate for Rust edits: lint + unit tests in ONE cargo target
# dir (clippy compiles, nextest reuses the artifacts, no second full build).
# Skips lint-extra/typos/reuse/audit/validate; run `just check` once before committing
# and `just validate` when data/*.xml or *.blp change.
fast: resources
    cargo clippy --all-targets --all-features -- -D warnings
    BREVE_REQUIRE_GTK={{require_gtk}} {{headless}} cargo nextest run --all-features

# Run every gate. This is the single command CI calls.
check: disk fmt-check clippy ratchet test lint-extra typos reuse audit wording-check
    @echo "✓ all quality gates passed"

# Write the metainfo's release blocks from CHANGELOG.md, the single record of each release. Run it
# after editing the changelog. A test fails while the two differ.
changelog:
    {{strings_tool}} changelog CHANGELOG.md data/{{app_id}}.metainfo.xml.in

# Bump the version and open a release section in CHANGELOG.md. One command replaces four hand edits,
# one of them by line number. `<summary>` is the one-line description. Write the list of changes in
# the section this opens, then run `just changelog`. `Cargo.lock` follows from the next build, and
# `tests/smoke.rs::every_file_states_the_same_version` guards the three files that matter. The
# summary reaches the script as an environment value, so no shell interprets it. A new tag drops the
# old tag's pinned commit: `just release-pin` sets it once the tag is public.
release version $summary:
    #!/usr/bin/env bash
    set -euo pipefail
    grep -qE "^[0-9]+\.[0-9]+\.[0-9]+$" <<< "{{version}}" \
        || { echo "version must read as X.Y.Z" >&2; exit 1; }
    grep -q "^## {{version}} " CHANGELOG.md \
        && { echo "{{version}} is already in CHANGELOG.md" >&2; exit 1; }
    sed -i "0,/^  version: '.*',$/s//  version: '{{version}}',/" meson.build
    sed -i "0,/^version = \".*\"$/s//version = \"{{version}}\"/" Cargo.toml
    sed -i "s/\"tag\": \"v.*\"/\"tag\": \"v{{version}}\"/" build-aux/flatpak/release/{{app_id}}.json
    python3 build-aux/flatpak/pin.py build-aux/flatpak/release/{{app_id}}.json
    python3 - "{{version}}" "$(date +%Y-%m-%d)" <<'PY'
    import os, sys
    version, today = sys.argv[1:3]
    summary = os.environ["summary"]
    text = open("CHANGELOG.md").read()
    # The section goes above the newest one, below the file's preamble.
    start = text.index("\n## ") + 1
    section = (
        f"## {version} ({today})\n\n"
        f"{summary}\n\n"
        f"- TODO: one line for each change that a user can see.\n\n"
    )
    open("CHANGELOG.md", "w").write(text[:start] + section + text[start:])
    PY
    just changelog
    echo "{{version}} opened in CHANGELOG.md. Write the list, run just changelog, then just check."

# Pin the release manifest's git source to the commit that the tag of `version` points to, so a
# moved tag can't change the build. Run it after the tag is in the public repository.
release-pin version:
    python3 build-aux/flatpak/pin.py build-aux/flatpak/release/{{app_id}}.json \
        "$(git rev-parse "v{{version}}^{commit}")"

# Install the git hooks: pre-commit, commit-msg and pre-push (see
# .pre-commit-config.yaml). In a fresh checkout `.git/hooks` holds only samples
# until this runs. Run it again after a change to the hook types.
#
# An editor or a dotfile setup often sets `core.hooksPath` account-wide, and
# `pre-commit` refuses to install while it is set at any scope. The account
# setting stays as it is. The shared hooks run first, from `.git/hooks`: a hook
# that pre-commit also installs is its `.legacy`, which pre-commit runs before
# its own gates, and each other hook is a shim. This checkout alone then reads
# `.git/hooks`, through a local `core.hooksPath`. To go back to the shared hooks:
# `git config --local --unset core.hooksPath`.
hooks:
    #!/usr/bin/env bash
    set -euo pipefail
    dir="$(cd "$(git rev-parse --git-common-dir)" && pwd -P)/hooks"
    shared="$(git config --global --get core.hooksPath || git config --system --get core.hooksPath || true)"
    shared="${shared/#\~/$HOME}"
    managed=" pre-commit commit-msg pre-push "
    # Shared hooks that end in `run-local-hook` run the hooks in .git/hooks themselves. A wrapper
    # here would call them back endlessly, so the wrappers are removed and git keeps the shared
    # directory.
    if [[ -n "$shared" && -x "$shared/run-local-hook" ]]; then
        for wrapper in "$dir"/*; do
            grep -qs 'Written by `just hooks`' "$wrapper" && rm -f "$wrapper"
        done
        git config --local --unset-all core.hooksPath || true
        GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 pre-commit install --install-hooks
        echo "the shared hooks run first, then the gates of this repository."
        exit 0
    fi
    if [[ -n "$shared" && -d "$shared" && "$shared" != "$dir" ]]; then
        for hook in "$shared"/*; do
            name="$(basename "$hook")"
            [[ -f "$hook" && -x "$hook" && "$name" != *.sample ]] || continue
            target="$dir/$name"
            [[ "$managed" == *" $name "* ]] && target="$dir/$name.legacy"
            printf '#!/bin/sh\n# The shared hook of this account. Written by `just hooks`.\nexec "%s" "$@"\n' "$hook" > "$target"
            chmod +x "$target"
            echo "• chained the shared $name"
        done
    fi
    git config --local --unset-all core.hooksPath || true
    GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 pre-commit install --install-hooks
    if [[ -n "$shared" ]]; then
        git config --local core.hooksPath "$dir"
    fi
    echo "the gates now run on each commit, on each commit message and on each push."

# Delete all build output: cargo, meson, and the AppImage and flatpak builds, which grow to tens of
# gigabytes. Finished AppImages stay. The next build is a full one.
prune:
    rm -rf target {{build_dir}} _appimage/build _appimage/build-fedora-43 \
        _appimage/build-fedora-43-aarch64 _appimage/AppDir _appimage/stage _appimage/tmp \
        _flatpak-build _flatpak-build-aarch64 _flatpak-repo .flatpak-builder _site _macos _win
    @echo "build output deleted. The next build is a full one."

# Write the last commit's time to build-stamp if it differs. Each build reads it: the update file
# names it, and About shows its date. See src/shell/updates.rs.
stamp:
    #!/usr/bin/env bash
    set -euo pipefail
    # A tree with no git history keeps the stamp it has.
    stamp="$(git log -1 --format=%ct 2>/dev/null)" || exit 0
    [[ "$(cat build-stamp 2>/dev/null)" == "$stamp" ]] || printf '%s\n' "$stamp" > build-stamp

# Build a testing AppImage, one file you can hand to someone. It builds in a Fedora 43 container and
# carries that image's glibc, so it starts on older distributions. Needs podman and a network
# connection. The Flatpak is the supported release.
# See build-aux/appimage/README.md.
appimage: stamp
    build-aux/appimage/container.sh

# Build the AppImage on this machine. This machine must be a Fedora 43 host.
appimage-host: stamp
    build-aux/appimage/build.sh

# On an Intel Mac: install the build dependencies from MacPorts binary archives.
macos-setup:
    build-aux/macos/setup.sh

# On a Mac: the dependencies, then a development build in _build.
macos-build:
    build-aux/macos/setup.sh --build

# On a Mac: a testing Breve.app with its libraries inside, in a .dmg for another Mac.
macos-bundle:
    build-aux/macos/bundle.sh

# In the MSYS2 UCRT64 shell: a testing folder with its DLLs inside, zipped for another PC.
windows-bundle:
    build-aux/windows/bundle.sh

# Run the check job of CI in its Fedora 43 container with 4 CPUs, as on the runner, on the working
# tree as it is. Needs podman. See the head of build-aux/ci-local/run.sh.
ci-local:
    build-aux/ci-local/run.sh

# Test the AppImage in Ubuntu 24.04 and 22.04 (podman, xvfb, no FUSE): startup, images with and
# without glycin's sandbox, and the desktop features. See build-aux/appimage/README.md. Run `just
# appimage` first.
appimage-smoke:
    build-aux/appimage/smoke.sh

# Build and test in a local FreeBSD VM (QEMU with KVM): 15 by default, or 14.
# The first run downloads the cloud image and installs the packages. See the
# head of build-aux/freebsd/vm.sh for the cache and the overrides.
freebsd release="15":
    build-aux/freebsd/vm.sh test {{release}}

# Build in the FreeBSD VM, without the tests.
freebsd-build release="15":
    build-aux/freebsd/vm.sh build {{release}}

# A release build in the FreeBSD VM, packed for pkg, with the GIF keys baked in as `just dist` does:
# _dist/<version>-<commit>/breve-<version>-freebsd<release>-amd64.pkg. One package per release: pkg refuses a
# package built for another major version.
freebsd-dist release="15":
    BREVE_BAKE_GIF_KEYS=1 build-aux/freebsd/vm.sh dist {{release}}

# Install the freebsd-dist package in a fresh VM, then delete that VM.
freebsd-smoke release="15":
    build-aux/freebsd/vm.sh smoke {{release}}

# Build in the FreeBSD VM, then open Breve in an X session in a QEMU window.
freebsd-run release="15":
    build-aux/freebsd/vm.sh run {{release}}

# A root shell in the FreeBSD VM, in the synced tree.
freebsd-ssh release="15":
    build-aux/freebsd/vm.sh ssh {{release}}

# Shut the FreeBSD VM down.
freebsd-stop release="15":
    build-aux/freebsd/vm.sh stop {{release}}

# Delete the image, the disk and the key of the FreeBSD VM.
freebsd-clean release="15":
    build-aux/freebsd/vm.sh clean {{release}}

# Build and install the flatpak locally, from the working tree and without network access.
# flatpak-builder installs the SDK from Flathub if it is missing. In a toolbox or distrobox, the
# build installs on the host too, because the host desktop reads only the host's flatpak installs.
flatpak: stamp
    flatpak-builder --force-clean --delete-build-dirs --user --install --install-deps-from=flathub \
        --repo=_flatpak-repo _flatpak-build build-aux/flatpak/{{app_id}}.json
    build-aux/flatpak/install-on-host.sh _flatpak-repo {{app_id}}
    flatpak build-update-repo --prune --prune-depth=1 _flatpak-repo >/dev/null

# The files to hand to someone: the Flatpak as one bundle and the AppImage, in
# _dist/<version>-<commit>/ under version-free names, with update.txt, their checksums and install
# notes for each. It builds both first, with the GIF keys from .klipy and .giphy sealed into both,
# as the local manifest does. See build-aux/dist.sh.
dist:
    just flatpak
    BREVE_BAKE_GIF_KEYS=1 just appimage
    build-aux/dist.sh

# `just dist` at full speed: every core at normal priority, for a build someone is waiting on. The
# machine is busy while it runs.
dist-fast:
    env -u CARGO_BUILD_JOBS just flatpak
    env -u CARGO_BUILD_JOBS APPIMAGE_NICE=0 BREVE_BAKE_GIF_KEYS=1 just appimage
    build-aux/dist.sh

# Upload the `just dist` output as GitHub release v<version>. Push the tag first.
publish:
    build-aux/publish.sh

# `just dist` for Linux on ARM (aarch64): the Flatpak and the AppImage, in
# _dist/<version>-<commit>-aarch64/ as Breve-aarch64.flatpak and Breve-aarch64.AppImage, the names
# that an ARM build links in its update notice. On an x86_64 machine qemu-user-static runs each
# compiler, so it is many times slower than `just dist`. The Flatpak isn't installed here. Both
# builds turn off LTO: under qemu, thin LTO of the last crate takes hours and prints no output, so
# the build looks stuck at its last step.
dist-arm: stamp
    flatpak-builder --arch=aarch64 --force-clean --delete-build-dirs --user --install-deps-from=flathub \
        --repo=_flatpak-repo _flatpak-build-aarch64 build-aux/flatpak/{{app_id}}.json
    flatpak build-update-repo --prune --prune-depth=1 _flatpak-repo >/dev/null
    APPIMAGE_ARCH=aarch64 BREVE_BAKE_GIF_KEYS=1 CARGO_PROFILE_RELEASE_LTO=off \
        build-aux/appimage/container.sh
    DIST_ARCH=aarch64 build-aux/dist.sh

# Fail when `binary` contains, in plain text, a GIF key from the environment or from a key file. It
# never prints a key. Run it on the unpacked binary: _flatpak-build/files/bin/breve.
gif-keys-check binary:
    build-aux/gif-keys-check.sh {{binary}}

# Write the crates listed in Cargo.lock to build-aux/flatpak/cargo-sources.json, for the offline
# flatpak build. `generator` is flatpak-cargo-generator.py from flatpak-builder-tools, and `python`
# needs aiohttp and tomlkit.
flatpak-sources generator="flatpak-cargo-generator.py" python="python3":
    {{python}} {{generator}} Cargo.lock -o build-aux/flatpak/cargo-sources.json
    echo >> build-aux/flatpak/cargo-sources.json
