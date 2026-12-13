#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Build a *testing* Breve folder that runs on a Windows PC with no MSYS2, and zip it.
# Runs in the MSYS2 UCRT64 shell with the packages of the testbuild note plus zip.
# Sign-in goes to a plain-text test keyring file, which Breve.cmd names (see windows_keyring.rs).
#
# Usage:  build-aux/windows/bundle.sh
# Output: _dist/Breve-<version>-windows-x86_64.zip
set -euo pipefail

SOURCE_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
HERE="$SOURCE_ROOT/build-aux/windows"
BUILD_DIR="$SOURCE_ROOT/_win/build"
VERSION="$(sed -n "s/^  version: '\(.*\)',$/\1/p" "$SOURCE_ROOT/meson.build")"
NAME="Breve-$VERSION-windows-x86_64"
STAGE="$SOURCE_ROOT/_win/$NAME"
# meson strips the drive from the prefix under DESTDIR; the files land in $STAGE/breve.
TOP="$STAGE/breve"
UCRT="${MINGW_PREFIX:-/ucrt64}"

for tool in meson zip objdump glib-compile-schemas gdk-pixbuf-query-loaders; do
    command -v "$tool" >/dev/null || { echo "error: $tool is missing (pacman -S it)" >&2; exit 1; }
done

meson setup "$BUILD_DIR" "$SOURCE_ROOT" --prefix=C:/breve -Dprofile=default -Dtest-keyring=true -Dweb-embed=disabled \
    --reconfigure 2>/dev/null \
    || meson setup "$BUILD_DIR" "$SOURCE_ROOT" --prefix=C:/breve -Dprofile=default -Dtest-keyring=true -Dweb-embed=disabled
meson compile -C "$BUILD_DIR"
rm -rf "$STAGE"
DESTDIR="$(cygpath -w "$STAGE")" meson install -C "$BUILD_DIR" --no-rebuild
[[ -x "$TOP/bin/breve.exe" ]] || { echo "error: no $TOP/bin/breve.exe" >&2; exit 1; }
cp "$HERE/Breve.cmd" "$STAGE/"

# GLib, GTK, gdk-pixbuf and GStreamer find these beside bin/, relative to their own DLLs.
cp "$UCRT"/share/glib-2.0/schemas/*.xml "$TOP/share/glib-2.0/schemas/"
glib-compile-schemas "$TOP/share/glib-2.0/schemas"
for dir in icons/Adwaita icons/hicolor gtksourceview-5; do
    if [[ -d "$UCRT/share/$dir" ]]; then
        mkdir -p "$TOP/share/$(dirname "$dir")"
        cp -R "$UCRT/share/$dir" "$TOP/share/$(dirname "$dir")/"
    fi
done
mkdir -p "$TOP/lib/gdk-pixbuf-2.0/2.10.0" "$TOP/lib/gstreamer-1.0"
cp -R "$UCRT/lib/gdk-pixbuf-2.0/2.10.0/loaders" "$TOP/lib/gdk-pixbuf-2.0/2.10.0/"
# gdk-pixbuf reads a relative loader path from its own top folder.
gdk-pixbuf-query-loaders "$TOP"/lib/gdk-pixbuf-2.0/2.10.0/loaders/*.dll \
    | sed "s|$(cygpath -m "$TOP")/||g; s|$TOP/||g" >"$TOP/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache"
if grep -v '^#' "$TOP/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache" | grep -q ':[\\/]'; then
    echo "error: loaders.cache still names a path on this PC" >&2
    exit 1
fi

# The AppImage's plugin list, with the Windows audio sink.
for plugin in coreelements playback typefindfunctions app audioconvert audioresample \
    videoconvertscale volume autodetect wasapi2 directsound level ogg opus gdkpixbuf \
    videofilter audiofx opusparse vorbis theora isomp4 matroska vpx aom audioparsers \
    wavparse flac mpg123 id3demux icydemux videoparsersbad dav1d; do
    if [[ -e "$UCRT/lib/gstreamer-1.0/libgst$plugin.dll" ]]; then
        cp "$UCRT/lib/gstreamer-1.0/libgst$plugin.dll" "$TOP/lib/gstreamer-1.0/"
    else
        echo "note: no GStreamer plugin $plugin" >&2
    fi
done

# Copies each DLL a file imports from $UCRT/bin into bin/, then the DLLs those import.
imports() { objdump -p "$1" | sed -n 's/^[[:space:]]*DLL Name: //p' | tr -d '\r'; }
queue=("$TOP/bin/breve.exe" "$TOP"/lib/gdk-pixbuf-2.0/2.10.0/loaders/*.dll "$TOP"/lib/gstreamer-1.0/*.dll)
while ((${#queue[@]})); do
    file="${queue[0]}"
    queue=("${queue[@]:1}")
    while IFS= read -r dll; do
        if [[ ! -e "$TOP/bin/$dll" && -e "$UCRT/bin/$dll" ]]; then
            cp "$UCRT/bin/$dll" "$TOP/bin/"
            queue+=("$TOP/bin/$dll")
        fi
    done < <(imports "$file")
done

# Every import must be in bin/ or be a part of Windows.
SYSTEM="$(cygpath -u "$SYSTEMROOT")/System32"
bad=0
for file in "$TOP"/bin/*.exe "$TOP"/bin/*.dll "$TOP"/lib/gdk-pixbuf-2.0/2.10.0/loaders/*.dll \
    "$TOP"/lib/gstreamer-1.0/*.dll; do
    while IFS= read -r dll; do
        if [[ ! -e "$TOP/bin/$dll" && ! -e "$SYSTEM/$dll" && "$dll" != api-ms-win-* ]]; then
            echo "error: $file imports $dll, which is not in the folder" >&2
            bad=1
        fi
    done < <(imports "$file")
done
((bad == 0)) || exit 1

mkdir -p "$SOURCE_ROOT/_dist"
rm -f "$SOURCE_ROOT/_dist/$NAME.zip"
(cd "$SOURCE_ROOT/_win" && zip -qr "$SOURCE_ROOT/_dist/$NAME.zip" "$NAME")
echo "$SOURCE_ROOT/_dist/$NAME.zip"
