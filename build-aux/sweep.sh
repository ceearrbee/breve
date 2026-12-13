#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Delete the build output that a newer build replaced. Each build recipe runs this first; the
# tree cleans itself.
#
# Cargo names each binary and library of this crate with a hash of its dependencies, features and
# toolchain. A change to any of them gives a new name, and cargo never deletes the old file. Each
# file is hundreds of MB. Editing the source rewrites the current files; a file of this crate
# that is days old belongs to an older build.
#
# Usage: sweep.sh                  sweep this tree
#        sweep.sh --tree DIR       sweep the tree at DIR (for the tests)
#        sweep.sh TARGET_DIR...    sweep the files of this crate in each
#                                  target directory only
set -euo pipefail

# A file of this crate this many days old or older can be deleted.
MAX_AGE_DAYS=3
# The newest files of this crate in each directory always stay; a build after a long pause
# doesn't start from nothing.
KEEP_NEWEST=60
# A dependency that no build has used for this many days can be deleted (cargo-sweep).
DEPENDENCY_DAYS=14
# How many of the newest `just dist` bundles stay, per architecture.
KEEP_DIST=3

swept=0
freed_kb=0

# Delete the paths in the arguments, and count them.
remove() {
    local path
    for path in "$@"; do
        [[ -e "$path" ]] || continue
        freed_kb=$(( freed_kb + $(du -sk "$path" | cut -f1) ))
        rm -rf "$path"
        swept=$(( swept + 1 ))
    done
}

# The paths in the arguments that are this many days old or older.
older_than() {
    local days="$1"
    shift
    (( $# > 0 )) || return 0
    find "$@" -maxdepth 0 -mtime +"$(( days - 1 ))" -print
}

# The old files of this crate in each target directory.
sweep_own() {
    local root deps file
    # "<mtime> <path>" for each file: GNU stat, else BSD stat.
    local mtime_name=(stat -c '%.9Y %n')
    stat -c '%.9Y' / >/dev/null 2>&1 || mtime_name=(stat -f '%m %N')
    for root in "$@"; do
        for deps in "$root"/*/deps "$root"/*/*/deps; do
            [[ -d "$deps" ]] || continue
            # Newest first. The names contain no space or newline.
            mapfile -t own < <(
                find "$deps" -maxdepth 1 -type f \( -name 'breve-*' \
                    -o -name 'libbreve-*' -o -name 'ste-*' -o -name 'smoke-*' \
                    -o -name 'potfiles-*' -o -name 'a11y-*' \) -exec "${mtime_name[@]}" {} + |
                    sort -rn | cut -d' ' -f2-
            )
            for file in "${own[@]:KEEP_NEWEST}"; do
                mapfile -t old < <(older_than "$MAX_AGE_DAYS" "$file")
                remove "${old[@]}"
            done
        done
    done
}

# Every build output of the tree at $1, other than this crate's files.
sweep_tree() {
    local tree="$1" suffix
    shopt -s nullglob

    # Target directories that no build writes to any more: `just build` and the tools build into
    # target/ (build-aux/cargo.sh, .cargo/config.toml).
    remove "$tree/_build/target" "$tree/tools/strings/target" "$tree/crates/ste/target"

    # Incremental compilation is off (.cargo/config.toml); its cache exists only where an older
    # build or another tool wrote it.
    mapfile -t old < <(older_than "$MAX_AGE_DAYS" "$tree"/target/*/incremental/*)
    remove "${old[@]}"

    # flatpak-builder keeps the build directory of a failed build.
    mapfile -t old < <(older_than 1 "$tree"/.flatpak-builder/build/*)
    remove "${old[@]}"

    # The newest bundles of each kind stay, and older ones are deleted. A folder that holds only a
    # FreeBSD package is a kind of its own. A folder with no bundle, left by a failed dist, doesn't
    # count.
    dist_kind() {
        if ! compgen -G "$1/*.pkg" > /dev/null && ! compgen -G "$1/*.flatpak" > /dev/null \
            && ! compgen -G "$1/*.AppImage" > /dev/null; then echo none
        elif [[ "$1" == *-aarch64 ]]; then echo aarch64
        elif compgen -G "$1/*.pkg" > /dev/null && ! compgen -G "$1/*.flatpak" > /dev/null \
            && ! compgen -G "$1/*.AppImage" > /dev/null; then echo freebsd
        else echo x86_64
        fi
    }
    for kind in x86_64 aarch64 freebsd; do
        mapfile -t bundles < <(
            for dir in "$tree"/_dist/*/; do
                dir="${dir%/}"
                if [[ "$(dist_kind "$dir")" == "$kind" ]]; then
                    printf '%s %s\n' "$(stat -c %Y "$dir" 2>/dev/null || stat -f %m "$dir")" "$dir"
                fi
            done | sort -rn | cut -d' ' -f2-
        )
        remove "${bundles[@]:KEEP_DIST}"
    done

    # The AppImage container build keeps its own target.
    sweep_own "$tree/target" "$tree"/_appimage/build-*/target

    # Old dependency versions, and builds from a toolchain that no longer exists, where cargo-sweep
    # is installed (`cargo install cargo-sweep`).
    if [[ -f "$tree/Cargo.toml" && -d "$tree/target" ]] && command -v cargo-sweep >/dev/null; then
        cargo sweep --time "$DEPENDENCY_DAYS" "$tree" >/dev/null 2>&1 || true
        if command -v rustup >/dev/null; then
            cargo sweep --installed "$tree" >/dev/null 2>&1 || true
        fi
    fi
}

if (( $# == 0 )); then
    sweep_tree "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
elif [[ "$1" == "--tree" && $# == 2 ]]; then
    sweep_tree "$2"
else
    sweep_own "$@"
fi

if (( swept > 0 )); then
    echo "swept $swept old build outputs ($(( freed_kb / 1024 ))M)"
fi
