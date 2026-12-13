#!/bin/sh
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Contents/MacOS/Breve of the test bundle: points GTK, GStreamer and Breve at Contents/Resources.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
RES="$(cd "$HERE/../Resources" && pwd)"
CACHE="$HOME/Library/Caches/Breve"
SUPPORT="$HOME/Library/Application Support/Breve"
mkdir -p "$CACHE"
mkdir -p -m 700 "$SUPPORT"

# Breve finds its installed /usr files under APPDIR.
export APPDIR="$RES"
export XDG_DATA_DIRS="$RES/usr/share"
export GSETTINGS_SCHEMA_DIR="$RES/usr/share/glib-2.0/schemas"
export FONTCONFIG_FILE="$RES/etc/fonts/fonts.conf"
export GST_PLUGIN_SYSTEM_PATH="$RES/usr/lib/gstreamer-1.0"
export GST_REGISTRY="$CACHE/gstreamer-registry.bin"
# No plugin scanner is bundled; plugins are read in this process.
export GST_REGISTRY_FORK=no
sed "s|@RES@|$RES|g" "$RES/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache.in" >"$CACHE/loaders.cache"
export GDK_PIXBUF_MODULE_FILE="$CACHE/loaders.cache"
# macOS has no Secret Service. The test keyring has a fixed password: its tokens are plain text.
export BREVE_KEYRING_FILE="$SUPPORT/test.keyring"

exec "$HERE/breve-bin" "$@"
