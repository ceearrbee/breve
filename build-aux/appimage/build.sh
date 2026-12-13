#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Build a *testing* AppImage of Breve.
#
# This is for quick "hand someone a single file to try" distribution, NOT a
# substitute for the Flatpak (which is the supported, sandboxed release format).
#
# **The AppImage carries its own glibc.** The GTK stack needs GTK 4.20 and libadwaita 1.8, which no
# old distribution has, and the libraries of a recent Fedora ask for glibc 2.42. So the AppImage
# holds the glibc and the dynamic loader of the build host, and `sharun` starts each program through
# that loader. The user's glibc doesn't matter. The deployment is `quick-sharun` from the
# Anylinux-AppImages project, which runs `sharun`. `just appimage` runs this script in the Fedora 43
# container from container.sh.
#
# glibc-floor.sh is the gate. It stops the build where a file in the AppDir needs a glibc symbol
# that the AppDir's glibc doesn't have, or where a program would run through the host's loader.
# smoke.sh starts the finished file on Ubuntu 22.04 and 24.04.
#
# Requirements (not present in CI; run on a normal desktop):
#   - network access (fetches quick-sharun and appimagetool once, cached)
#   - xvfb-run, because quick-sharun starts Breve for a few seconds to find the
#     libraries that it loads at run time
#   - the GNOME build deps already needed by `just build`
#
# Usage:  build-aux/appimage/build.sh, or build-aux/appimage/container.sh
# Output: _appimage/Breve-<arch>.AppImage
set -euo pipefail

SOURCE_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
HERE="$SOURCE_ROOT/build-aux/appimage"
APP_ID="io.github.ceearrbee.Breve"
ARCH="$(uname -m)"
BUILD_DIR="${APPIMAGE_BUILD_DIR:-$SOURCE_ROOT/_appimage/build}"
# The container's toolchain and crates differ from the host's; its cargo output stays out of
# target/.
export CARGO_TARGET_DIR="$BUILD_DIR/target"
STAGE="$SOURCE_ROOT/_appimage/stage"
APPDIR="$SOURCE_ROOT/_appimage/AppDir"
TOOLS="$SOURCE_ROOT/_appimage/tools"
OUT_DIR="$SOURCE_ROOT/_appimage"

# Allow running the helper AppImages without FUSE, such as in containers.
export APPIMAGE_EXTRACT_AND_RUN="${APPIMAGE_EXTRACT_AND_RUN:-1}"

# Each download is pinned: a version and the SHA-256 of the file. A changed file stops the build.
# quick-sharun pins and checks what it downloads itself (sharun, its helper libraries and
# cross-libc-dlopen).
QUICK_SHARUN_COMMIT=697e280d874ea7c974e1fe6bd3979a86336bb5bd
QUICK_SHARUN_SHA256=b38ac233f0b56a03bb10565f6b074a43ce016939faee44ae8bb23d6e66c2d553
APPIMAGETOOL_VERSION=1.9.1
RUNTIME_TAG=20251108
case "$ARCH" in
    x86_64)
        APPIMAGETOOL_SHA256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
        RUNTIME_SHA256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
    aarch64)
        APPIMAGETOOL_SHA256=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
        RUNTIME_SHA256=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444 ;;
    *) echo "error: no pins for $ARCH: the pins are for x86_64 and aarch64" >&2; exit 1 ;;
esac

mkdir -p "$TOOLS"
fetch() { # url dest sha256
    if [[ -f "$2" ]] && printf '%s  %s\n' "$3" "$2" | sha256sum -c --status; then
        return
    fi
    echo "• fetching $(basename "$2")"
    curl -fsSL "$1" -o "$2.part"
    if ! printf '%s  %s\n' "$3" "$2.part" | sha256sum -c --status; then
        rm -f "$2.part"
        echo "error: $(basename "$2") does not match its pinned SHA-256" >&2
        exit 1
    fi
    chmod +x "$2.part"
    mv -f "$2.part" "$2"
}
QUICK_SHARUN="$TOOLS/quick-sharun-$QUICK_SHARUN_COMMIT.sh"
APPIMAGETOOL="$TOOLS/appimagetool-$APPIMAGETOOL_VERSION-$ARCH"
RUNTIME="$TOOLS/runtime-$RUNTIME_TAG-$ARCH"
fetch "https://raw.githubusercontent.com/pkgforge-dev/Anylinux-AppImages/$QUICK_SHARUN_COMMIT/useful-tools/quick-sharun.sh" \
    "$QUICK_SHARUN" "$QUICK_SHARUN_SHA256"
fetch "https://github.com/AppImage/appimagetool/releases/download/$APPIMAGETOOL_VERSION/appimagetool-${ARCH}.AppImage" \
    "$APPIMAGETOOL" "$APPIMAGETOOL_SHA256"
fetch "https://github.com/AppImage/type2-runtime/releases/download/$RUNTIME_TAG/runtime-${ARCH}" \
    "$RUNTIME" "$RUNTIME_SHA256"

# A build bakes in no GIF key unless asked: each user saves a key in Settings. BREVE_BAKE_GIF_KEYS=1
# (or the older BREVE_BAKE_GIF_KEY=1) bakes in the keys from $KLIPY_API_KEY or .klipy and
# $GIPHY_API_KEY or .giphy, sealed by build.rs, and then checks that no plain copy is in the binary.
BAKE=false
if [[ "${BREVE_BAKE_GIF_KEYS:-${BREVE_BAKE_GIF_KEY:-0}}" == "1" ]]; then
    BAKE=true
fi
$BAKE && echo "• baking the GIF keys, sealed" \
    || echo "• no GIF key baked: each user saves one in Settings"

# 1. Release build, installed into a clean stage under /usr.
echo "• meson install → stage"
rm -rf "$STAGE" "$APPDIR"
meson setup "$BUILD_DIR" "$SOURCE_ROOT" --prefix=/usr -Dprofile=default -Dweb-embed=enabled "-Dbake-gif-keys=$BAKE" -Dupdate-notice=appimage --reconfigure 2>/dev/null \
    || meson setup "$BUILD_DIR" "$SOURCE_ROOT" --prefix=/usr -Dprofile=default -Dweb-embed=enabled "-Dbake-gif-keys=$BAKE" -Dupdate-notice=appimage
meson compile -C "$BUILD_DIR"
DESTDIR="$STAGE" meson install -C "$BUILD_DIR"
BINARY="$STAGE/usr/bin/breve"
if $BAKE; then
    "$SOURCE_ROOT/build-aux/gif-keys-check.sh" "$BINARY"
fi
# An AppImage installs no D-Bus service; a menu entry that says
# DBusActivatable would start nothing. Launch it by Exec instead.
sed -i '/^DBusActivatable=/d' "$STAGE/usr/share/applications/${APP_ID}.desktop"
rm -rf "$STAGE/usr/share/dbus-1"

# 2. What quick-sharun deploys. It takes each program and library in the list, plus the libraries
# each one links. A short run of Breve also finds the libraries that Breve loads at run time.
LIB_DIR="${LIB_DIR:-$(pkg-config --variable=libdir glib-2.0)}"

# GStreamer plugins. GTK plays media through GstPlay, and the bundled libgstreamer looks for its
# plugins beside itself, in the AppDir, not on the user's machine. Without plugins there, GstPlay
# finds no `playbin3` and aborts the process at the first video or voice message. So the plugins and
# the scanner are bundled too. The first list is what playback needs. The second list is the
# formats: the script takes each one that this host has, and names the others. There is no FFmpeg
# (gst-libav): it pulled samba, tesseract and shaderc into the bundle, and the codecs below cover
# what a Matrix client plays. An MP4 holds H.264 in a form that openh264 accepts only through
# h264parse, from videoparsersbad: without it, a video's sound plays but its picture doesn't.
GST_PLUGIN_DIR="${GST_PLUGIN_DIR:-$LIB_DIR/gstreamer-1.0}"
GST_SCANNER="${GST_SCANNER:-/usr/libexec/gstreamer-1.0/gst-plugin-scanner}"
# A voice message is recorded through level, opus and ogg. The poster frame of an outgoing video
# comes through gdkpixbuf (the sink) and videofilter (the flip). Playback at 1.5x and 2x keeps
# its pitch through scaletempo, from audiofx.
GST_REQUIRED=(coreelements playback typefindfunctions app audioconvert audioresample
    videoconvertscale volume autodetect pulseaudio level ogg opus gdkpixbuf videofilter audiofx)
GST_FORMATS=(opusparse vorbis theora isomp4 matroska vpx aom audioparsers
    wavparse flac mpg123 id3demux icydemux fdkaac openh264 dav1d
    videoparsersbad deinterlace opengl)
command -v gst-inspect-1.0 >/dev/null \
    || { echo "error: need gst-inspect-1.0 to check the bundled plugins" >&2; exit 1; }
command -v xvfb-run >/dev/null \
    || { echo "error: need xvfb-run (dnf install xorg-x11-server-Xvfb)" >&2; exit 1; }
[[ -x "$GST_SCANNER" ]] \
    || { echo "error: no gst-plugin-scanner at $GST_SCANNER (set GST_SCANNER)" >&2; exit 1; }
deploy=("$BINARY")
for plugin in "${GST_REQUIRED[@]}"; do
    [[ -e "$GST_PLUGIN_DIR/libgst$plugin.so" ]] \
        || { echo "error: libgst$plugin.so is not in $GST_PLUGIN_DIR (set GST_PLUGIN_DIR)" >&2; exit 1; }
    deploy+=("$GST_PLUGIN_DIR/libgst$plugin.so")
done
for plugin in "${GST_FORMATS[@]}"; do
    if [[ -e "$GST_PLUGIN_DIR/libgst$plugin.so" ]]; then
        deploy+=("$GST_PLUGIN_DIR/libgst$plugin.so")
    else
        echo "• no GStreamer plugin '$plugin' on this host - that format does not play"
    fi
done
deploy+=("$GST_SCANNER")
if [[ -e "$GST_PLUGIN_DIR/libgstopenh264.so" ]] \
    && [[ ! -e "$GST_PLUGIN_DIR/libgstvideoparsersbad.so" ]]; then
    echo "error: openh264 is bundled without videoparsersbad (h264parse): an MP4" >&2
    echo "       video would play its sound and show no picture." >&2
    exit 1
fi

# The image loaders of glycin. gdk-pixbuf and GTK decode each picture through glycin, which starts
# one loader program per format. Without them, no avatar or picture shows on a machine that has no
# glycin.
GLYCIN_LOADERS=(/usr/libexec/glycin-loaders/*/glycin-*)
[[ -x "${GLYCIN_LOADERS[0]}" ]] \
    || { echo "error: no glycin loaders in /usr/libexec/glycin-loaders" >&2; exit 1; }
deploy+=("${GLYCIN_LOADERS[@]}")

# The composer's spell check. libspelling asks enchant, and enchant loads its provider (Hunspell)
# from a folder compiled into libenchant. The provider is bundled, and a fix below points that
# folder at the AppDir. The dictionaries come from the host (/usr/share/hunspell).
ENCHANT_PROVIDER="${ENCHANT_PROVIDER:-$LIB_DIR/enchant-2/enchant_hunspell.so}"
[[ -f "$ENCHANT_PROVIDER" ]] \
    || { echo "error: no enchant provider at $ENCHANT_PROVIDER (set ENCHANT_PROVIDER)" >&2; exit 1; }
deploy+=("$ENCHANT_PROVIDER")

# The GLVND OpenGL front end is bundled as one set. GTK and WebKit link libEGL, libGLX and
# libGLdispatch, and libepoxy loads libGL, libGLESv2 and libOpenGL at run time. If some came from
# this build and others from the host, two versions of the front end met in one process and OpenGL
# broke: GTK stopped on Ubuntu 22.04, and WebKit's web process found no glViewport. The drivers
# aren't bundled. The host's vendor libraries (libEGL_mesa, libGLX_mesa and the DRI drivers) load
# behind the front end.
GLVND_LIBRARIES=(libEGL.so.1 libGLX.so.0 libGLdispatch.so.0 libGL.so.1 libGLESv2.so.2 libOpenGL.so.0)
for library in "${GLVND_LIBRARIES[@]}"; do
    [[ -e "$LIB_DIR/$library" ]] \
        || { echo "error: $library is not in $LIB_DIR; GLVND must travel as one set" >&2; exit 1; }
    deploy+=("$LIB_DIR/$library")
done

# The embedded player for video sites (src/chat/row/embed.rs) is WebKitGTK, which runs each page in
# helper processes. WebKit starts them from a folder compiled into it, and loads its injected bundle
# from another. Both are bundled (see the fixes below). WebKit's sandbox stays on: the host's
# bubblewrap and xdg-dbus-proxy run it, and the app gives the sandbox the image mount. If the host
# has no bubblewrap, the player stops and the app opens the video in the browser.
WEBKIT_LIBEXEC="${WEBKIT_LIBEXEC:-/usr/libexec/webkitgtk-6.0}"
WEBKIT_BUNDLE="${WEBKIT_BUNDLE:-$LIB_DIR/webkitgtk-6.0/injected-bundle}"
WEBKIT_HELPERS=(WebKitWebProcess WebKitNetworkProcess WebKitGPUProcess)
[[ -x "$WEBKIT_LIBEXEC/WebKitWebProcess" ]] \
    || { echo "error: no WebKitWebProcess in $WEBKIT_LIBEXEC (set WEBKIT_LIBEXEC)" >&2; exit 1; }
for helper in "${WEBKIT_HELPERS[@]}"; do
    [[ -x "$WEBKIT_LIBEXEC/$helper" ]] && deploy+=("$WEBKIT_LIBEXEC/$helper")
done
deploy+=("$WEBKIT_BUNDLE/libwebkitgtkinjectedbundle.so")

# quick-sharun needs a patchelf that understands the DT_RELR section used by modern distributions
# (patchelf 0.18 and later).
SYS_PATCHELF="$(command -v patchelf || true)"
pe_ver="$([[ -n "$SYS_PATCHELF" ]] && "$SYS_PATCHELF" --version | awk '{print $2}')"
if [[ -z "$SYS_PATCHELF" ]] \
    || [[ "$(printf '%s\n0.18\n' "$pe_ver" | sort -V | head -1)" != "0.18" ]]; then
    echo "error: need system patchelf >= 0.18 (RELR-aware)." >&2
    echo "       Install it, e.g.:  sudo dnf install patchelf" >&2
    exit 1
fi

# The run of Breve that finds the libraries reads its files from $APPDIR, as the AppImage does;
# the stage copies its data into the AppDir first. The `usr` folder leaves the AppDir after the
# deployment.
mkdir -p "$APPDIR/usr/share" "$OUT_DIR/tmp"
cp -a "$STAGE/usr/share/." "$APPDIR/usr/share/"
echo "• quick-sharun → AppDir (the log is $OUT_DIR/quick-sharun.log)"
export APPDIR TMPDIR="$OUT_DIR/tmp" LIB_DIR
export DESKTOP="$STAGE/usr/share/applications/${APP_ID}.desktop"
export ICON="$STAGE/usr/share/icons/hicolor/scalable/apps/${APP_ID}.svg"
export STARTUPWMCLASS="$APP_ID"
# DEPLOY_DATADIR: Breve brings its own data. DEPLOY_GSTREAMER: the list above names the plugins.
# USE_HOST_DRIVERS_EXPERIMENTAL: no graphics driver is bundled. The host's drivers load at run time,
# and GTK draws with Cairo where there are none. NO_STRIP: the Fedora libraries contain no debug
# data.
export DEPLOY_DATADIR=0 DEPLOY_GSTREAMER=0 USE_HOST_DRIVERS_EXPERIMENTAL=1 NO_STRIP=1
export STRACE_BINARY=breve STRACE_TIME=8
if ! GSETTINGS_SCHEMA_DIR="$STAGE/usr/share/glib-2.0/schemas" \
    "$QUICK_SHARUN" "${deploy[@]}" > "$OUT_DIR/quick-sharun.log" 2>&1; then
    tail -40 "$OUT_DIR/quick-sharun.log" >&2
    echo "error: quick-sharun failed. The whole log is $OUT_DIR/quick-sharun.log" >&2
    exit 1
fi

# 3. Fixes after the deployment.
#
# The preload libraries that forward OpenGL calls to the host's libraries
# (USE_HOST_DRIVERS_EXPERIMENTAL) would hide the bundled front end. They are removed.
rm -f "$APPDIR"/lib/sharun-preload/{egl,gl,gles}-fwd.so
for library in "${GLVND_LIBRARIES[@]}"; do
    [[ -e "$APPDIR/lib/$library" ]] \
        || { echo "error: quick-sharun did not bundle $library; GLVND must travel as one set" >&2; exit 1; }
done

# Breve finds its data under $APPDIR/usr (src/lib.rs), and sharun's AppDir keeps it in share. A link
# makes both names point to one folder.
cp -a "$STAGE/usr/share/." "$APPDIR/share/"
glib-compile-schemas "$APPDIR/share/glib-2.0/schemas"
rm -rf "${APPDIR:?}/usr"
ln -s . "$APPDIR/usr"

# quick-sharun points each /usr path that it finds in a binary at a random folder in /tmp, and an
# AppRun hook links that folder to the AppDir. A folder in the shared /tmp that another user created
# first would hold that user's files; the link is unsafe. It also doesn't fit Fedora's layout:
# WebKit's helpers are in libexec and lib64. The fix undoes each patch. Breve's and WebKit's paths
# go back to /usr. The other libraries read a path relative to the AppDir, and sharun starts each
# program in the AppDir (SHARUN_WORKING_DIR below). A relative path keeps the original's length:
# "/usr/lib" becomes "././/lib".
hook="$APPDIR/bin/01-path-mapping-hardcoded.hook"
if [[ -f "$hook" ]]; then
    eval "$(grep -E '^_tmp_(bin|lib|share)=' "$hook")"
    # shellcheck disable=SC2154  # the three names come from the hook
    export TMP_BIN="/tmp/$_tmp_bin" TMP_LIB="/tmp/$_tmp_lib" TMP_SHARE="/tmp/$_tmp_share"
    export REL_BIN="././/bin" REL_LIB="././/lib" REL_SHARE="././/share"
    export USR_BIN="/usr/bin" USR_LIB="/usr/lib" USR_SHARE="/usr/share"
    [[ ${#TMP_BIN} -eq ${#REL_BIN} && ${#TMP_LIB} -eq ${#REL_LIB} && ${#TMP_SHARE} -eq ${#REL_SHARE} ]] \
        || { echo "error: the folders of quick-sharun changed their length" >&2; exit 1; }
    while IFS= read -r -d '' file; do
        [[ "$file" -ef "$APPDIR/sharun" ]] && continue
        case "$file" in
            "$APPDIR"/shared/bin/breve | "$APPDIR"/lib/libwebkitgtk-6.0.so.*)
                LC_ALL=C perl -0777 -pi -e 's{\Q$ENV{TMP_BIN}\E}{$ENV{USR_BIN}}g; s{\Q$ENV{TMP_LIB}\E}{$ENV{USR_LIB}}g; s{\Q$ENV{TMP_SHARE}\E}{$ENV{USR_SHARE}}g' "$file"
                ;;
            *)
                LC_ALL=C perl -0777 -pi -e 's{\Q$ENV{TMP_BIN}\E}{$ENV{REL_BIN}}g; s{\Q$ENV{TMP_LIB}\E}{$ENV{REL_LIB}}g; s{\Q$ENV{TMP_SHARE}\E}{$ENV{REL_SHARE}}g' "$file"
                ;;
        esac
    done < <(grep -rlaZF -e "$TMP_BIN" -e "$TMP_LIB" -e "$TMP_SHARE" "$APPDIR/lib" "$APPDIR/shared/bin" || true)
    rm -f "$hook"
    if grep -rqaF -e "$TMP_BIN" -e "$TMP_LIB" -e "$TMP_SHARE" "$APPDIR/lib" "$APPDIR/shared/bin"; then
        echo "error: a path of quick-sharun in /tmp is still in the bundle" >&2
        exit 1
    fi
fi
# The relative paths read lib64, and a library reads its data from the same folder.
ln -sfn lib "$APPDIR/lib64"
# shellcheck disable=SC2016  # sharun expands ${SHARUN_DIR}, and the shell does not
echo 'SHARUN_WORKING_DIR=${SHARUN_DIR}' >> "$APPDIR/.env"

# WebKit reads its helpers' folders from the library. Each folder keeps the length of its string:
# "/usr" becomes "././", a path relative to the working folder. The helpers are sharun launchers,
# which start the program through the bundled loader, also inside WebKit's sandbox. The sandbox and
# the D-Bus proxy come from the host: /usr/bin/bwrap and /usr/bin/xdg-dbus-proxy stay as they are,
# and the bundle contains neither. A bundled bubblewrap might not be able to create the user
# namespace that a distribution with AppArmor (Ubuntu 24.04) grants only to profiled programs such
# as /usr/bin/bwrap.
WEBKIT_LIB="$(find "$APPDIR/lib" -maxdepth 1 -name 'libwebkitgtk-6.0.so.*' -type f | head -1)"
[[ -n "$WEBKIT_LIB" ]] || { echo "error: quick-sharun did not bundle libwebkitgtk-6.0" >&2; exit 1; }
perl -0777 -pi -e 's{/usr(/libexec/webkitgtk-6\.0)}{././$1}g; s{/usr(/lib64/webkitgtk-6\.0/injected-bundle/)}{././$1}g' "$WEBKIT_LIB"
if grep -qaE '/usr/(libexec/webkitgtk-6\.0|lib64/webkitgtk-6\.0/injected-bundle/)' "$WEBKIT_LIB" \
    || ! grep -qa '././/libexec/webkitgtk-6.0' "$WEBKIT_LIB"; then
    echo "error: the folders of the WebKit helpers in $WEBKIT_LIB did not change;" >&2
    echo "       the player would start the WebKit of the host, or none." >&2
    exit 1
fi
mkdir -p "$APPDIR/libexec/webkitgtk-6.0"
for helper in "${WEBKIT_HELPERS[@]}"; do
    [[ -e "$APPDIR/bin/$helper" ]] && mv -f "$APPDIR/bin/$helper" "$APPDIR/libexec/webkitgtk-6.0/$helper"
done
rm -f "$APPDIR"/shared/bin/{bwrap,xdg-dbus-proxy} "$APPDIR"/bin/{bwrap,xdg-dbus-proxy}
[[ -e "$APPDIR/libexec/webkitgtk-6.0/WebKitWebProcess" \
    && -e "$APPDIR/lib/webkitgtk-6.0/injected-bundle/libwebkitgtkinjectedbundle.so" ]] \
    || { echo "error: the WebKit helpers or the injected bundle are not in the AppDir" >&2; exit 1; }

# The picture loaders. gdk-pixbuf and GTK decode each picture through glycin, which
# starts one loader program per format and puts it in a bubblewrap sandbox.
# quick-sharun turns that sandbox off (a preload library, glycin-fix.so), because
# glycin cannot start a loader that is a sharun launcher: the launcher calls lstat,
# which glycin's seccomp filter does not allow, and it needs the whole AppDir. This
# build keeps the sandbox and makes it work:
#   - bin/bwrap (glycin-bwrap.sh) comes first in PATH. It runs the host's
#     bubblewrap with glycin's filter and namespaces, binds the AppDir
#     read-only, and starts the real loader through the bundled dynamic loader.
#     With no usable bubblewrap, glycin starts the loaders without a sandbox.
#   - The loader configuration (the bare names of the loaders) leaves
#     $APPDIR/share, which every program that Breve starts reads through
#     XDG_DATA_DIRS: a host picture viewer started from Breve would read it and
#     find no loader. It goes to libexec/glycin, and the bundled libglycin reads
#     it from the variable BREVE_GLY_CONFS instead of GLYCIN_DATA_DIR (the name
#     in the library changes, with the same length). gio-launch-desktop removes
#     it, and the GLYCIN_DATA_DIR that Breve sets, from the programs Breve starts.
rm -f "$APPDIR"/lib/sharun-preload/glycin-fix.so
GLYCIN_CONFS="$APPDIR/libexec/glycin/glycin-loaders"
[[ -d "$APPDIR/share/glycin-loaders" ]] \
    || { echo "error: quick-sharun did not bundle the glycin loader configuration" >&2; exit 1; }
mkdir -p "$APPDIR/libexec/glycin"
rm -rf "$GLYCIN_CONFS"
mv "$APPDIR/share/glycin-loaders" "$GLYCIN_CONFS"
shopt -s nullglob
glycin_confs=("$GLYCIN_CONFS"/*/conf.d/*.conf)
shopt -u nullglob
(( ${#glycin_confs[@]} > 0 )) \
    || { echo "error: the glycin loader configuration holds no .conf file" >&2; exit 1; }
# Each loader is a bare name that bin/bwrap and PATH can resolve to a program in the AppDir.
while IFS= read -r exec_line; do
    exec_name="${exec_line#Exec=}"
    exec_name="${exec_name//[[:space:]]/}"
    if [[ "$exec_name" == */* || ! -x "$APPDIR/shared/bin/$exec_name" || ! -e "$APPDIR/bin/$exec_name" ]]; then
        echo "error: a glycin configuration names '$exec_name', which is not a bare name of a" >&2
        echo "       program in shared/bin and bin of the AppDir." >&2
        exit 1
    fi
done < <(grep -h '^Exec=' "${glycin_confs[@]}")
GLYCIN_LIB="$(find "$APPDIR/lib" -maxdepth 1 -name 'libglycin-2.so.*' -type f | head -1)"
[[ -n "$GLYCIN_LIB" ]] || { echo "error: quick-sharun did not bundle libglycin-2" >&2; exit 1; }
perl -0777 -pi -e 's/GLYCIN_DATA_DIR/BREVE_GLY_CONFS/g' "$GLYCIN_LIB"
if grep -qaF GLYCIN_DATA_DIR "$GLYCIN_LIB" \
    || [[ "$(grep -aoF BREVE_GLY_CONFS "$GLYCIN_LIB" | wc -l)" != 1 ]]; then
    echo "error: $GLYCIN_LIB does not hold the variable GLYCIN_DATA_DIR exactly once;" >&2
    echo "       the loader configuration would not be found, or it would leak." >&2
    exit 1
fi
# The glycin crate in Breve keeps the name in machine code, so Breve copies
# BREVE_GLY_CONFS to GLYCIN_DATA_DIR at start (support::image_size).
cat > "$APPDIR/bin/30-breve-glycin.hook" <<'HOOK'
#!/bin/sh
# The loader configuration of glycin as it is bundled in this AppImage. See
# build-aux/appimage/build.sh. The bundled libglycin reads this variable instead of GLYCIN_DATA_DIR,
# and Breve copies it to GLYCIN_DATA_DIR for its own glycin crate.
export BREVE_GLY_CONFS="$APPDIR/libexec/glycin"
HOOK
rm -f "$APPDIR/bin/bwrap" "$APPDIR/shared/bin/bwrap"
install -m 0755 "$HERE/glycin-bwrap.sh" "$APPDIR/bin/bwrap"
if [[ "$APPDIR/bin/bwrap" -ef "$APPDIR/sharun" ]]; then
    echo "error: bin/bwrap is a launcher of sharun, and it must be glycin-bwrap.sh" >&2
    exit 1
fi
if [[ -e "$APPDIR/lib/sharun-preload/glycin-fix.so" ]] || grep -qs glycin-fix "$APPDIR/.preload"; then
    echo "error: glycin-fix.so is in the AppDir; it turns the glycin sandbox off" >&2
    exit 1
fi
if find "$APPDIR/share" -ipath '*glycin-loaders*' | grep -q .; then
    echo "error: a glycin loader configuration is under \$APPDIR/share, which programs that" >&2
    echo "       Breve starts would read." >&2
    exit 1
fi

# The spell check. libenchant loads its providers from the folder compiled into it
# (/usr/lib64/enchant, and "-2" is added at run time). The string changes to a path relative to the
# working folder, which sharun sets to the AppDir, as for the WebKit helpers above: "/usr" becomes
# "././", the same length. The provider must be in that folder. The dictionaries come from the host:
# the provider reads <XDG_DATA_DIRS>/hunspell, which is /usr/share/hunspell.
ENCHANT_LIB="$(find "$APPDIR/lib" -maxdepth 1 -name 'libenchant-2.so.*' -type f | head -1)"
[[ -n "$ENCHANT_LIB" ]] || { echo "error: quick-sharun did not bundle libenchant-2" >&2; exit 1; }
perl -0777 -pi -e 's{/usr(/lib64/enchant)}{././$1}g' "$ENCHANT_LIB"
if grep -qaF '/usr/lib64/enchant' "$ENCHANT_LIB" || ! grep -qaF '././/lib64/enchant' "$ENCHANT_LIB"; then
    echo "error: the provider folder in $ENCHANT_LIB did not change; the spell check" >&2
    echo "       would look for its provider on the machine of the user." >&2
    exit 1
fi
[[ -f "$APPDIR/lib/enchant-2/enchant_hunspell.so" ]] \
    || { echo "error: quick-sharun did not bundle the enchant provider in lib/enchant-2" >&2; exit 1; }
[[ -e "$APPDIR/lib/libhunspell-1.7.so.0" ]] \
    || { echo "error: the enchant provider needs libhunspell, which is not in the AppDir" >&2; exit 1; }

# Programs that Breve starts. GIO starts a host application ("Open in another app") through
# $GIO_LAUNCH_DESKTOP. Without a fix, that application gets PATH and XDG_DATA_DIRS with the AppDir
# first, and starts in the AppDir. gio-launch-desktop.sh replaces sharun's launcher and restores the
# host's values, which the hook saves before sharun changes them.
rm -f "$APPDIR/bin/gio-launch-desktop" "$APPDIR/shared/bin/gio-launch-desktop"
install -m 0755 "$HERE/gio-launch-desktop.sh" "$APPDIR/bin/gio-launch-desktop"
cat > "$APPDIR/bin/40-breve-launch.hook" <<'HOOK'
#!/bin/sh
# The host's environment, for the programs that Breve starts. See
# build-aux/appimage/gio-launch-desktop.sh. AppRun has put $APPDIR/bin in front of PATH, and sharun
# will change XDG_DATA_DIRS and the working folder.
BREVE_HOST_PWD=$PWD
_path=$PATH
while :; do
    case $_path in
    "$APPDIR/bin:"*) _path=${_path#"$APPDIR/bin:"} ;;
    *) break ;;
    esac
done
BREVE_HOST_PATH=$_path
unset _path
if [ -n "${XDG_DATA_DIRS+set}" ]; then
    BREVE_HOST_XDG_DATA_DIRS=$XDG_DATA_DIRS
    export BREVE_HOST_XDG_DATA_DIRS
fi
BREVE_HOST_ENV=1
export BREVE_HOST_ENV BREVE_HOST_PATH BREVE_HOST_PWD
HOOK
if [[ "$APPDIR/bin/gio-launch-desktop" -ef "$APPDIR/sharun" ]]; then
    echo "error: bin/gio-launch-desktop is a launcher of sharun, and it must be gio-launch-desktop.sh" >&2
    exit 1
fi

# TLS for the player. WebKit gets TLS from glib-networking and GnuTLS, and the
# Fedora build of GnuTLS reads two things from places that other distributions
# lack:
#   - The default priority comes from /etc/crypto-policies/back-ends/gnutls.config.
#     Without that file, glib-networking sets no priority and no handshake works.
#     The TLS hook sets G_TLS_GNUTLS_PRIORITY in that case.
#   - The trust comes from the p11-kit trust module, which reads the folders
#     /etc/pki/ca-trust/source and /usr/share/pki/ca-trust-source. The build
#     changes that string to a file in the user's config folder (p11-kit
#     expands "~/.config"), and the TLS hook links the file to the host's CA
#     bundle. The new string is shorter; NUL bytes fill the rest.
P11_TRUST="$APPDIR/lib/pkcs11/p11-kit-trust.so"
if [[ -f "$P11_TRUST" ]]; then
    export P11_OLD='/etc/pki/ca-trust/source:/usr/share/pki/ca-trust-source'
    # shellcheck disable=SC2088  # the library expands the tilde, and the shell must not
    export P11_NEW='~/.config/breve-appimage/ca-bundle.pem'
    perl -0777 -pi -e 's{\Q$ENV{P11_OLD}\E\0}{$ENV{P11_NEW} . ("\0" x (length($ENV{P11_OLD}) + 1 - length($ENV{P11_NEW})))}e' "$P11_TRUST"
    if ! grep -qaF "$P11_NEW" "$P11_TRUST" || grep -qaF "$P11_OLD" "$P11_TRUST"; then
        echo "error: the trust folders in $P11_TRUST did not change; the player" >&2
        echo "       would trust no certificate on a machine that is not Fedora." >&2
        exit 1
    fi
else
    echo "error: quick-sharun did not bundle the p11-kit trust module" >&2
    exit 1
fi
cat > "$APPDIR/bin/10-breve-tls.hook" <<'HOOK'
#!/bin/sh
# TLS as it is bundled in this AppImage. See build-aux/appimage/build.sh.
if [ ! -r /etc/crypto-policies/back-ends/gnutls.config ]; then
    export G_TLS_GNUTLS_PRIORITY="${G_TLS_GNUTLS_PRIORITY:-NORMAL:%COMPAT}"
fi
for _bundle in /etc/ssl/certs/ca-certificates.crt /etc/pki/tls/certs/ca-bundle.crt \
    /etc/pki/tls/cert.pem /etc/ssl/cert.pem /var/lib/ca-certificates/ca-bundle.pem; do
    if [ -f "$_bundle" ]; then
        _dir="${XDG_CONFIG_HOME:-$HOME/.config}/breve-appimage"
        { mkdir -p "$_dir" && ln -sfn "$_bundle" "$_dir/ca-bundle.pem"; } 2>/dev/null || :
        break
    fi
done
HOOK

# The text stack is bundled as one set. Pango measures a glyph with the bundle's harfbuzz and
# fontconfig, and cairo draws it with its own freetype. If one of them came from the host, GTK would
# clip the top of each letter.
for library in libharfbuzz.so.0 libfreetype.so.6 libfontconfig.so.1; do
    [[ -e "$APPDIR/lib/$library" ]] && continue
    echo "error: quick-sharun did not bundle $library; the text stack must" >&2
    echo "       travel as one set, or the tops of letters are clipped." >&2
    exit 1
done

# These libraries came with gst-libav's FFmpeg. FFmpeg is gone from the bundle, and with it samba
# (libavformat), tesseract (libavfilter) and shaderc (libplacebo): they require a newer glibc than
# many machines have, and a Matrix client needs none of them. The build stops if one comes back, and
# names what needs it.
consumers_of() { # soname
    while IFS= read -r -d '' file; do
        if readelf -d "$file" 2>/dev/null | grep -q "Shared library: \[$1"; then
            printf '         %s\n' "${file#"$APPDIR"/}"
        fi
    done < <(find "$APPDIR" -type f \( -name '*.so*' -o -perm -u+x \) -print0)
}
forbidden=0
for pattern in 'libavcodec.so*' 'libavformat.so*' 'libavfilter.so*' 'libavutil.so*' \
    'libavdevice.so*' 'libswscale.so*' 'libswresample.so*' 'libpostproc.so*' \
    'libsmbclient.so*' '*-private-samba.so*' 'libsamba-*.so*' 'libtesseract.so*' 'libshaderc*.so*'; do
    for library in "$APPDIR"/lib/$pattern; do
        [[ -e "$library" ]] || continue
        echo "error: ${library##*/} is in the bundle, and it must not be. It is needed by:" >&2
        consumers_of "${library##*/}" | head -5 >&2
        forbidden=1
    done
done
(( forbidden == 0 )) || exit 1

# Point GStreamer at its registry. The registry gets its own file: the default one is shared with
# every GStreamer app the user runs, and a scan of the bundle would replace it with a list of only
# these plugins. sharun sets the paths of the plugins and the scanner.
cat > "$APPDIR/bin/20-breve-gstreamer.hook" <<'HOOK'
#!/bin/sh
# GStreamer as it is bundled in this AppImage. See build-aux/appimage/build.sh.
export GST_REGISTRY_1_0="${XDG_CACHE_HOME:-$HOME/.cache}/breve-appimage/gstreamer-1.0/registry.bin"
unset GST_PLUGIN_PATH GST_PLUGIN_PATH_1_0
HOOK
# The gate: the bundle must contain playbin3, read the way the AppImage reads it, and its scanner
# must run through the bundled loader.
GST_CHECK_REGISTRY="$(mktemp)"
if ! LD_LIBRARY_PATH="$APPDIR/lib" \
    GST_PLUGIN_SYSTEM_PATH_1_0="$APPDIR/lib/gstreamer-1.0" \
    GST_PLUGIN_SCANNER_1_0="$APPDIR/lib/gstreamer-1.0/gst-plugin-scanner" \
    GST_REGISTRY_1_0="$GST_CHECK_REGISTRY" \
    gst-inspect-1.0 playbin3 >/dev/null 2>&1; then
    rm -f "$GST_CHECK_REGISTRY"
    echo "error: the bundled GStreamer has no playbin3; the AppImage would abort" >&2
    echo "       at the first video or voice message." >&2
    exit 1
fi
rm -f "$GST_CHECK_REGISTRY"

# libadwaita manages its own styling, and GDK picks the backend (Wayland where available). No hook
# may force GTK_THEME or pin GDK_BACKEND to x11.
if grep -rqE '^[[:space:]]*(export[[:space:]]+)?(GTK_THEME|GDK_BACKEND)=' \
    "$APPDIR/AppRun.sh" "$APPDIR/AppRun.lib" "$APPDIR/.env" "$APPDIR"/bin/*.hook; then
    echo "error: a hook of the AppDir sets GTK_THEME or GDK_BACKEND; a libadwaita" >&2
    echo "       Wayland app must not have GTK_THEME set nor GDK_BACKEND pinned." >&2
    exit 1
fi

# The glibc gate. The AppImage carries this host's glibc; that is the limit, unless
# APPIMAGE_GLIBC_MAX names another.
"$HERE/glibc-floor.sh" "$APPDIR" "${APPIMAGE_GLIBC_MAX:-}" | tee "$OUT_DIR/glibc-floor.log"
bundled_glibc="$(sed -n 's/^• glibc in the AppDir: \([0-9.]*\) .*/\1/p' "$OUT_DIR/glibc-floor.log")"

# The test probe for smoke.sh. It is not part of the AppImage: smoke.sh puts it in a copy of the
# AppDir. It links against this host's libraries, which are the AppDir's libraries. fixtures.sh
# makes one small picture of each format that glycin decodes.
PROBE_DIR="$OUT_DIR/probes"
rm -rf "$PROBE_DIR"
mkdir -p "$PROBE_DIR"
gcc -O1 -Wall -Wno-deprecated-declarations -o "$PROBE_DIR/desktopprobe" "$HERE/probes/probe.c" \
    $(pkg-config --cflags --libs gdk-pixbuf-2.0 libspelling-1 fontconfig gstreamer-1.0 gio-unix-2.0)
"$HERE/probes/fixtures.sh" "$PROBE_DIR/fixtures"

# 4. Package the AppDir. A running AppImage refuses a write (ETXTBSY); write beside it and
# rename: the running copy keeps its inode.
PART="$OUT_DIR/.Breve-${ARCH}.AppImage.part"
rm -f "$PART"
ARCH="$ARCH" "$APPIMAGETOOL" --runtime-file "$RUNTIME" "$APPDIR" "$PART"
mv -f "$PART" "$OUT_DIR/Breve-${ARCH}.AppImage"
# The AppImage contains the AppDir; the folders it came from can be deleted.
rm -rf "$STAGE" "$APPDIR" "$OUT_DIR/tmp"

# The file the running app reads to learn that this build exists. It contains the build stamp that
# the binary carries. See src/shell/updates.rs.
"$SOURCE_ROOT/build-aux/update-file.sh" "$OUT_DIR/update.txt"
VERSION="$(head -n 1 "$OUT_DIR/update.txt")"

echo "✓ $OUT_DIR/Breve-${ARCH}.AppImage"
echo "✓ $OUT_DIR/update.txt ($VERSION)"
if [[ -n "$bundled_glibc" ]]; then
    echo "• carries glibc $bundled_glibc, thus the glibc of the machine does not matter"
else
    echo "• the glibc of the AppDir could not be read, thus it is not stated"
fi
echo "• run build-aux/appimage/smoke.sh (just appimage-smoke) to start it in Ubuntu 22.04 and 24.04"
