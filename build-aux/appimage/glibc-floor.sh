#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# The glibc gate of the AppImage. The AppImage carries a glibc and its dynamic loader, and sharun
# starts each program through that loader. So the user's glibc doesn't matter, but one rule must
# hold: each ELF file in the AppDir must be satisfied by the glibc that ships with it.
#
# The script does three checks:
#   1. No ELF file asks for a GLIBC_ symbol version above the limit. The limit
#      is the version of the glibc in the AppDir, or the second argument.
#   2. Each GLIBC_ version that a file asks for is one that the glibc in the
#      AppDir defines. This catches a tag such as GLIBC_ABI_GNU2_TLS.
#   3. Each program runs through the AppDir's loader: each program that has
#      an interpreter is in shared/bin, has a sharun launcher with its name, and
#      finds each library it needs through the AppDir's loader.
#
# It prints the highest version that any file needs, and the files that need it. It exits with
# status 1 at the first failed check, after naming each failing file.
#
# Usage:  glibc-floor.sh <AppDir> [max]
set -euo pipefail
export LC_ALL=C

usage() {
    echo "usage: ${0##*/} <AppDir> [max]" >&2
    exit 2
}
[[ $# -ge 1 && $# -le 2 ]] || usage
APPDIR="$(cd "$1" && pwd -P)"
MAX="${2:-}"

fail=0
problem() {
    echo "error: $*" >&2
    fail=1
}

for part in sharun AppRun lib/lib.path shared/bin; do
    [[ -e "$APPDIR/$part" ]] || { echo "error: $APPDIR/$part is missing" >&2; exit 2; }
done
LOADER="$(find "$APPDIR/lib" -maxdepth 1 -name 'ld-linux-*.so.*' -print -quit)"
LIBC="$APPDIR/lib/libc.so.6"
[[ -n "$LOADER" && -e "$LIBC" ]] \
    || { echo "error: no glibc loader or libc.so.6 in $APPDIR/lib" >&2; exit 2; }

is_elf() { # file
    [[ -f "$1" && "$(od -An -tx1 -N4 "$1" 2>/dev/null | tr -d ' \n')" == 7f454c46 ]]
}

# The GLIBC_ versions that a file defines (the glibc libraries) or needs.
glibc_versions() { # defines|needs, file
    readelf -V "$2" 2>/dev/null | awk -v want="$1" '
        /^Version definition section/ { mode = "defines"; next }
        /^Version needs section/      { mode = "needs"; next }
        /^Version symbols section/    { mode = ""; next }
        mode == want && match($0, /Name: GLIBC_[A-Za-z0-9_.]+/) {
            print substr($0, RSTART + 6, RLENGTH - 6)
        }' | sort -u
}

# What the AppDir's glibc defines: the loader, libc and the libraries that glibc ships next to it.
defined="$(for name in "$LIBC" "$LOADER" "$APPDIR"/lib/libm.so.* "$APPDIR"/lib/libdl.so.* \
    "$APPDIR"/lib/libpthread.so.* "$APPDIR"/lib/librt.so.* "$APPDIR"/lib/libresolv.so.* \
    "$APPDIR"/lib/libutil.so.*; do
    [[ -e "$name" ]] && glibc_versions defines "$name"
done | sort -u)"
numeric='^GLIBC_[0-9]+(\.[0-9]+)*$'
bundled="$(grep -E "$numeric" <<< "$defined" | sort -V | tail -1)"
[[ -n "$bundled" ]] || { echo "error: could not read the glibc version of $LIBC" >&2; exit 2; }
limit="${MAX:-${bundled#GLIBC_}}"
echo "• glibc in the AppDir: ${bundled#GLIBC_} (lib/${LIBC##*/}), limit: $limit"

# 1 and 2: the versions that each ELF file needs.
needs_file="$(mktemp)"
trap 'rm -f "$needs_file"' EXIT
count=0
while IFS= read -r -d '' file; do
    [[ "$file" -ef "$APPDIR/sharun" ]] && continue
    is_elf "$file" || continue
    count=$((count + 1))
    while IFS= read -r version; do
        printf '%s\t%s\n' "$version" "${file#"$APPDIR"/}"
    done < <(glibc_versions needs "$file")
done < <(find "$APPDIR" -type f -print0) > "$needs_file"

floor="$(cut -f1 "$needs_file" | grep -E "$numeric" | sort -Vu | tail -1 || true)"
if [[ -n "$floor" ]]; then
    echo "• the highest glibc version that a file needs: ${floor#GLIBC_}"
    awk -F'\t' -v v="$floor" '$1 == v { print "    " $2 }' "$needs_file" | head -5
else
    echo "• no file needs a versioned glibc symbol"
fi
echo "• read $count ELF files"
if [[ -n "$floor" ]] \
    && [[ "$(printf '%s\n%s\n' "${floor#GLIBC_}" "$limit" | sort -V | tail -1)" != "$limit" ]]; then
    problem "a file needs glibc ${floor#GLIBC_}, which is above the limit $limit:"
    awk -F'\t' -v v="$floor" '$1 == v { print "         " $2 }' "$needs_file" >&2
fi
while IFS=$'\t' read -r version file; do
    grep -qxF "$version" <<< "$defined" && continue
    problem "$file needs $version, and the glibc in the AppDir does not define it"
done < <(sort -u "$needs_file")

# 3: each program runs through the AppDir's loader.
library_path="$APPDIR/lib"
while IFS= read -r line; do
    [[ "$line" == +* ]] && library_path+=":$APPDIR/lib${line#+}"
done < "$APPDIR/lib/lib.path"

cmp -s "$APPDIR/AppRun" "$APPDIR/sharun" || problem "AppRun is not the sharun launcher"
for program in "$APPDIR"/shared/bin/*; do
    is_elf "$program" || continue
    name="${program##*/}"
    if [[ -z "$(find "$APPDIR" -name "$name" -not -path "$APPDIR/shared/*" \
        -samefile "$APPDIR/sharun" -print -quit)" ]]; then
        problem "shared/bin/$name has no sharun launcher: nothing runs it through the bundled loader"
    fi
    # `--list` is `ldd` for the AppDir's loader. Each library must come from the AppDir or from the
    # host: none may be missing.
    listing="$("$LOADER" --library-path "$library_path" --list "$program" 2>&1 || true)"
    if grep -q 'not found' <<< "$listing"; then
        problem "shared/bin/$name misses a library for the loader of the AppDir:"
        grep 'not found' <<< "$listing" | sed 's/^/         /' >&2
    fi
    libc_path="$(awk '$1 == "libc.so.6" { print $3 }' <<< "$listing")"
    if [[ -n "$libc_path" && "$libc_path" != "$APPDIR"/* ]]; then
        problem "shared/bin/$name takes libc.so.6 from $libc_path, not from the AppDir"
    fi
done
# A program with an interpreter that sharun doesn't start would run through the host's loader. A
# library can also have an interpreter (libc.so.6 does).
while IFS= read -r -d '' file; do
    [[ "$file" -ef "$APPDIR/sharun" || "$file" == "$APPDIR"/shared/bin/* || "$file" == *.so* ]] && continue
    is_elf "$file" || continue
    if readelf -l "$file" 2>/dev/null | grep -q 'Requesting program interpreter'; then
        problem "${file#"$APPDIR"/} has an interpreter and is not a sharun launcher: it would use the loader of the machine"
    fi
done < <(find "$APPDIR" -type f -perm -u+x -print0)

if (( fail )); then
    echo "the glibc gate failed" >&2
    exit 1
fi
echo "✓ every file is satisfied by the glibc in the AppDir, and every program runs through its loader"
