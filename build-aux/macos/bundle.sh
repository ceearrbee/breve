#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Build a *testing* Breve.app that runs on a Mac with no MacPorts, and pack it in a .dmg.
# Runs on a Mac with the MacPorts deps of setup.sh, which also runs this with --bundle.
# The app keeps its sign-in in a file keyring with a fixed password (see launcher.sh).
# Written for macOS's bash 3.2.
#
# Usage:  build-aux/macos/bundle.sh
# Output: _dist/Breve-<version>-macos-<arch>.dmg
set -euo pipefail

SOURCE_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
HERE="$SOURCE_ROOT/build-aux/macos"
APP_ID="io.github.ceearrbee.Breve"
ARCH="$(uname -m)"
PREFIX="${BREVE_MACOS_PREFIX:-/opt/local}"
# libspelling, built by setup.sh.
DEPS="${BREVE_MACOS_DEPS:-$HOME/.local/breve-deps}"
BUILD_DIR="$SOURCE_ROOT/_macos/build"
STAGE="$SOURCE_ROOT/_macos/stage"
APP="$STAGE/Breve.app"
RES="$APP/Contents/Resources"
USR="$RES/usr"
VERSION="$(sed -n "s/^  version: '\(.*\)',$/\1/p" "$SOURCE_ROOT/meson.build")"

# rustup first; a MacPorts rust can't override the pin in rust-toolchain.toml.
export PATH="$HOME/.cargo/bin:$DEPS/bin:$PREFIX/bin:$PATH"
export PKG_CONFIG_PATH="$DEPS/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
for tool in cargo meson dylibbundler rsvg-convert iconutil glib-compile-schemas gdk-pixbuf-query-loaders; do
    command -v "$tool" >/dev/null || { echo "error: $tool is missing (see setup.sh)" >&2; exit 1; }
done

meson setup "$BUILD_DIR" "$SOURCE_ROOT" --prefix=/usr -Dprofile=default -Dtest-keyring=true -Dweb-embed=disabled \
    --reconfigure 2>/dev/null \
    || meson setup "$BUILD_DIR" "$SOURCE_ROOT" --prefix=/usr -Dprofile=default -Dtest-keyring=true -Dweb-embed=disabled
meson compile -C "$BUILD_DIR"
rm -rf "$STAGE"
mkdir -p "$APP/Contents/MacOS"
DESTDIR="$RES" meson install -C "$BUILD_DIR" --no-rebuild
mv "$USR/bin/breve" "$APP/Contents/MacOS/breve-bin"
cp "$HERE/launcher.sh" "$APP/Contents/MacOS/Breve"
chmod 755 "$APP/Contents/MacOS/Breve"

# GTK's own settings schemas beside Breve's, compiled together.
cp "$PREFIX"/share/glib-2.0/schemas/*.xml "$USR/share/glib-2.0/schemas/"
glib-compile-schemas "$USR/share/glib-2.0/schemas"

for dir in icons/Adwaita icons/hicolor gtksourceview-5 mime; do
    if [[ -d "$PREFIX/share/$dir" ]]; then
        mkdir -p "$USR/share/$(dirname "$dir")"
        cp -RL "$PREFIX/share/$dir" "$USR/share/$(dirname "$dir")/"
    fi
done

# Picture loaders. The cache names each loader by path; it is kept with @RES@ in place of the
# bundle's path, and the launcher writes the real one on each start.
PIXBUF_DIR="$(pkg-config --variable=gdk_pixbuf_moduledir gdk-pixbuf-2.0)"
LOADERS="$USR/lib/gdk-pixbuf-2.0/2.10.0/loaders"
mkdir -p "$LOADERS"
cp "$PIXBUF_DIR"/*.so "$LOADERS/" 2>/dev/null || true
# Queried before dylibbundler renames their libraries, while they still load from MacPorts.
# With no loader file, GTK's built-in PNG and JPEG loaders still work.
if ls "$LOADERS"/*.so >/dev/null 2>&1; then
    gdk-pixbuf-query-loaders "$LOADERS"/*.so | sed "s|$RES|@RES@|g"
fi >"$USR/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache.in"

# GStreamer plays media and records voice messages. The list follows the AppImage's, with the
# macOS audio and video plugins in place of PulseAudio.
GST_DIR="$PREFIX/lib/gstreamer-1.0"
mkdir -p "$USR/lib/gstreamer-1.0"
for plugin in coreelements playback typefindfunctions app audioconvert audioresample \
    videoconvertscale volume autodetect osxaudio applemedia level ogg opus gdkpixbuf \
    videofilter audiofx opusparse vorbis theora isomp4 matroska vpx aom audioparsers \
    wavparse flac mpg123 id3demux icydemux videoparsersbad dav1d; do
    if [[ -e "$GST_DIR/libgst$plugin.dylib" ]]; then
        cp "$GST_DIR/libgst$plugin.dylib" "$USR/lib/gstreamer-1.0/"
    else
        echo "note: no GStreamer plugin $plugin" >&2
    fi
done

# Every library the program and its plugins load moves into Frameworks, renamed to @rpath/.
# MacPorts links some libraries (librsvg) with no spare header room; a new name must be no
# longer than $PREFIX/lib/; @executable_path/../Frameworks/ doesn't fit there.
fix_args=(-x "$APP/Contents/MacOS/breve-bin")
for module in "$LOADERS"/*.so "$USR"/lib/gstreamer-1.0/*.dylib; do
    [[ -e "$module" ]] && fix_args+=(-x "$module")
done
dylibbundler -of -b -cd -s "$PREFIX/lib" "${fix_args[@]}" \
    -d "$APP/Contents/Frameworks/" -p @rpath/

# breve-bin holds the one rpath; its shortened names free the room for it. dyld searches the
# main program's rpaths for plugins too.
while IFS= read -r -d '' file; do
    file -b "$file" | grep -q '^Mach-O' || continue
    # One delete per copy: a file can carry the same rpath twice.
    # awk reads to the end: an early exit would stop otool with SIGPIPE under pipefail.
    while rpath="$(otool -l "$file" | awk '/cmd LC_RPATH$/ && !n++ { getline; getline;
        sub(/^ *path /, ""); sub(/ \(offset [0-9]+\)$/, ""); print }')" \
        && [[ -n "$rpath" ]]; do
        before="$(otool -l "$file" | grep -c 'cmd LC_RPATH$')"
        install_name_tool -delete_rpath "$rpath" "$file"
        after="$(otool -l "$file" | grep -c 'cmd LC_RPATH$' || true)"
        (( after < before )) || { echo "error: can't delete rpath $rpath from $file" >&2; exit 1; }
    done
done < <(find "$APP" -type f -print0)
install_name_tool -add_rpath @executable_path/../Frameworks "$APP/Contents/MacOS/breve-bin"

# Fonts come from the Mac. Breve adds its bundled fonts itself.
mkdir -p "$RES/etc/fonts"
cat >"$RES/etc/fonts/fonts.conf" <<'EOF'
<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <dir>/System/Library/Fonts</dir>
  <dir>/Library/Fonts</dir>
  <dir prefix="xdg">fonts</dir>
  <dir>~/Library/Fonts</dir>
  <cachedir prefix="xdg">breve-fontconfig</cachedir>
</fontconfig>
EOF

# The icon, from the app's SVG.
ICONSET="$STAGE/Breve.iconset"
mkdir -p "$ICONSET"
SVG="$SOURCE_ROOT/data/icons/hicolor/scalable/apps/$APP_ID.svg"
for size in 16 32 128 256 512; do
    rsvg-convert -w "$size" -h "$size" "$SVG" -o "$ICONSET/icon_${size}x${size}.png"
    rsvg-convert -w $((size * 2)) -h $((size * 2)) "$SVG" -o "$ICONSET/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$ICONSET" -o "$RES/Breve.icns"
rm -rf "$ICONSET"

# MacPorts builds for this Mac's release; an older macOS can't run the bundle.
MIN_OS="$(sw_vers -productVersion | cut -d. -f1).0"
cat >"$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>$APP_ID</string>
  <key>CFBundleName</key><string>Breve</string>
  <key>CFBundleDisplayName</key><string>Breve</string>
  <key>CFBundleExecutable</key><string>Breve</string>
  <key>CFBundleIconFile</key><string>Breve</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>$MIN_OS</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Breve records voice messages with the microphone.</string>
</dict>
</plist>
EOF

# install_name_tool breaks each library's signature. An ad hoc one is enough to run; Gatekeeper
# still asks on the first open.
# --deep skips the Mach-O files under Resources; each is signed first.
find "$APP/Contents/Frameworks" "$USR/lib" -type f \( -name '*.dylib' -o -name '*.so' \) \
    -exec codesign --force --sign - {} \;
codesign --force --deep --sign - "$APP"
"$HERE/check.sh" "$APP"

mkdir -p "$SOURCE_ROOT/_dist"
DMG="$SOURCE_ROOT/_dist/Breve-$VERSION-macos-$ARCH.dmg"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname Breve -srcfolder "$STAGE" -ov -format UDZO "$DMG"
echo "$DMG"
