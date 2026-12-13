#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Fails when a Mach-O file in the bundle loads a library by an absolute path outside the system
# (/usr/lib, /System/Library) or by a bare relative name, loads an @rpath/, @loader_path/ or
# @executable_path/ name that isn't in the bundle, or has an rpath other than breve-bin's one into
# Frameworks, when a symbolic link points outside the bundle, or when the bundle's signature
# doesn't verify.
# Usage: build-aux/macos/check.sh Breve.app
set -euo pipefail
APP="${1%/}"
FRAMEWORKS="$APP/Contents/Frameworks"
ROOT="$(cd -P "$APP" && pwd -P)"
MAIN="$APP/Contents/MacOS/breve-bin"
[[ -f "$MAIN" ]] || { echo "error: $MAIN is missing" >&2; exit 1; }
bad=0
# The whole name after `name` or `path`: a name can hold a space.
NAME='sub(/^ *(name|path) /, ""); sub(/ \(offset [0-9]+\)$/, ""); print'
# A link that leaves the bundle loads a file only this Mac has; `find -type f` skips links.
while IFS= read -r -d '' link; do
    dest="$(readlink "$link")"
    # An absolute link names this Mac's build folder, even when it points inside the bundle.
    case "$dest" in
        /*)
            echo "error: $link points to an absolute path" >&2
            bad=1
            continue
            ;;
    esac
    # `cd -P` follows each link before `..`, as the kernel and dyld do.
    dest="$(dirname "$link")/$dest"
    if [[ -d "$dest" ]]; then
        dir="$(cd -P "$dest" 2>/dev/null && pwd -P)" || dir=""
    else
        dir="$(cd -P "$(dirname "$dest")" 2>/dev/null && pwd -P)" || dir=""
    fi
    if [[ -z "$dir" || "$dir/" != "$ROOT/"* ]]; then
        echo "error: $link points outside the bundle" >&2
        bad=1
    fi
done < <(find "$APP" -type l -print0)
while IFS= read -r -d '' file; do
    file -b "$file" | grep -q '^Mach-O' || continue
    # Only the load commands count: a library's own id names where it was built, which is harmless.
    loads="$(otool -l "$file" \
        | awk '/cmd LC_(LOAD|LOAD_WEAK|REEXPORT|LOAD_UPWARD|LAZY_LOAD)_DYLIB$/ { getline; getline; '"$NAME"' }')"
    # No sort: a duplicate rpath must show.
    rpaths="$(otool -l "$file" | awk '/cmd LC_RPATH$/ { getline; getline; '"$NAME"' }')"
    if printf '%s\n' "$loads" "$rpaths" | grep -E '^/' | grep -vE '^(/usr/lib|/System/Library)/'; then
        echo "error: $file loads the above from outside the bundle and the system" >&2
        bad=1
    fi
    while IFS= read -r name; do
        case "$name" in
            @rpath/*) target="$FRAMEWORKS/${name#@rpath/}" ;;
            @loader_path/*) target="$(dirname "$file")/${name#@loader_path/}" ;;
            @executable_path/*) target="$(dirname "$MAIN")/${name#@executable_path/}" ;;
            /* | "") continue ;;
            *)
                # dyld reads a bare name against the working directory.
                echo "error: $file loads $name by a relative name" >&2
                bad=1
                continue
                ;;
        esac
        # `..` can climb out of the bundle to a file only this Mac has.
        dir="$(cd -P "$(dirname "$target")" 2>/dev/null && pwd -P)" || dir=""
        if [[ -z "$dir" || "$dir/" != "$ROOT/"* || ! -e "$target" ]]; then
            echo "error: $file loads $name, which isn't in the bundle" >&2
            bad=1
        fi
    done <<<"$loads"
    expected=""
    [[ "$file" == "$MAIN" ]] && expected="@executable_path/../Frameworks"
    if [[ "$rpaths" != "$expected" ]]; then
        echo "error: $file has rpaths [$rpaths], expected [$expected]" >&2
        bad=1
    fi
done < <(find "$APP" -type f -print0)
codesign --verify --deep --strict "$APP" || { echo "error: $APP's signature doesn't verify" >&2; bad=1; }
[[ $bad -eq 0 ]] && echo "ok: every library is inside $APP"
exit "$bad"
