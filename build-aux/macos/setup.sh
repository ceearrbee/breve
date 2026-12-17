#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Install Breve's build dependencies on an Intel Mac from MacPorts, then build. Binary archives
# cover all but cairo, pango, GStreamer, gtk4 and gtksourceview5, which need Quartz. Homebrew has no Intel
# macOS bottles since September 2026; it compiles every formula there.
# Written for macOS's bash 3.2.
#
# Usage:  build-aux/macos/setup.sh            dependencies only
#         build-aux/macos/setup.sh --build    and a development build in _build
#         build-aux/macos/setup.sh --run      build, then start it with a test keyring
#         build-aux/macos/setup.sh --bundle   and the .dmg of bundle.sh
# After the first setup only the plain form updates the dependencies.
set -euo pipefail

SOURCE_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
PREFIX="${BREVE_MACOS_PREFIX:-/opt/local}"
DEPS="${BREVE_MACOS_DEPS:-$HOME/.local/breve-deps}"
ENV_FILE="$SOURCE_ROOT/_macos/env.sh"
MODE="${1:-}"

# libspelling has no port. Same release and checksum as the Flatpak manifest.
SPELLING_VERSION=0.4.10
SPELLING_SHA256=56e3f01a3a18b575beea4c34349f99cdaba316e1f7c271b1231f7bcf5d9af73b

PORTS="gtk4 libadwaita gtksourceview5 enchant2 icu glib2 gdk-pixbuf2 librsvg
    adwaita-icon-theme hicolor-icon-theme fontconfig gettext
    gstreamer1 gstreamer1-gst-plugins-base gstreamer1-gst-plugins-good
    gstreamer1-gst-plugins-bad
    meson ninja pkgconfig blueprint-compiler git dylibbundler"
# Binary archives only: a source build of these would compile MacPorts' rust first.
OPTIONAL_PORTS="just sccache"

die() { echo "error: $*" >&2; exit 1; }
note() { echo "• $*" >&2; }

case "$MODE" in
    ""|--build|--run|--bundle) ;;
    *) die "unknown option $MODE (use --build, --run or --bundle)" ;;
esac
[[ "$(uname -s)" == Darwin ]] || die "this script is for macOS"
[[ "$(id -u)" != 0 ]] || die "run it as yourself; it calls sudo for MacPorts"

xcode-select -p >/dev/null 2>&1 || {
    xcode-select --install || true
    die "the Command Line Tools are missing. Finish their installer, then run this again"
}
[[ -x "$PREFIX/bin/port" ]] || die "MacPorts is missing. Install the macOS 15 package from
       https://www.macports.org/install.php, open a new terminal, then run this again"

# Intel Homebrew lives in /usr/local, which Apple's linker searches by default: a second glib
# there links into the build beside MacPorts' and crashes at start.
if [[ -e /usr/local/lib/libglib-2.0.dylib && -z "${BREVE_ALLOW_BREW:-}" ]]; then
    die "Homebrew's glib is in /usr/local/lib and would mix with MacPorts' libraries.
       Uninstall Homebrew's GTK stack (brew uninstall --ignore-dependencies glib gtk4 ...)
       or set BREVE_ALLOW_BREW=1 to go on anyway"
fi

export PATH="$HOME/.cargo/bin:$DEPS/bin:$PREFIX/bin:$PREFIX/sbin:$PATH"
export PKG_CONFIG_PATH="$DEPS/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"

# MacPorts' archives are X11 builds, and its gtk4 turns GStreamer media off in every variant. A
# copy of the gtk4 port with media on goes in a local tree ahead of the default one; then gtk4 and
# the ports that must match its backend build from source as +quartz.
OVERLAY="$PREFIX/var/breve-ports"
DEFAULT_TREE="$PREFIX/var/macports/sources/rsync.macports.org/macports/release/tarballs/ports"

install_overlay() {
    local sources="$PREFIX/etc/macports/sources.conf" tmp
    [[ -d "$DEFAULT_TREE/gnome/gtk4" ]] \
        || die "no gtk4 port in $DEFAULT_TREE; this script expects MacPorts' default rsync source"
    tmp="$(mktemp -d)"
    cp -R "$DEFAULT_TREE/gnome/gtk4" "$tmp/gtk4"
    [[ "$(grep -c -- '-Dmedia-gstreamer=disabled' "$tmp/gtk4/Portfile")" == 1 ]] \
        || die "the gtk4 Portfile changed; check its media-gstreamer option by hand"
    sed -i '' 's/-Dmedia-gstreamer=disabled/-Dmedia-gstreamer=enabled/' "$tmp/gtk4/Portfile"
    printf '\ndepends_lib-append port:gstreamer1-gst-plugins-base port:gstreamer1-gst-plugins-bad\n' \
        >>"$tmp/gtk4/Portfile"
    sudo rm -rf "$OVERLAY"
    sudo mkdir -p "$OVERLAY/gnome"
    sudo cp -R "$tmp/gtk4" "$OVERLAY/gnome/gtk4"
    rm -rf "$tmp"
    # The macports user builds from here, whatever this user's umask.
    sudo chmod -R a+rX "$OVERLAY"
    (cd "$OVERLAY" && sudo portindex >/dev/null)
    if ! grep -q "^file://$OVERLAY\$" "$sources"; then
        tmp="$(mktemp)"
        awk -v line="file://$OVERLAY" '!/^#/ && /\[default\]/ && !done {print line; done = 1} {print}' \
            "$sources" >"$tmp"
        sudo cp "$tmp" "$sources"
        rm -f "$tmp"
    fi
}

# Installs or switches a port to the variants given after its name. These build from source.
is_active() { port -q installed "$1" | grep -q active; }

install_variant() {
    if is_active "$1"; then
        # rev-upgrade would rebuild x11 dependents of the old stack mid-switch.
        sudo port -N upgrade --enforce-variants --no-rev-upgrade "$@"
    else
        sudo port -N install "$@"
    fi
}

install_ports() {
    sudo port -N selfupdate
    install_overlay
    local wanted="" missing="" port
    for port in $PORTS; do
        port -q info --name "$port" >/dev/null 2>&1 || missing="$missing $port"
    done
    [[ -z "$missing" ]] || die "MacPorts has no port named:$missing"
    # An installed port that selfupdate made outdated stays old under `port install`.
    sudo port -N upgrade outdated || note "some ports didn't upgrade; see above"
    note "building cairo, pango, GStreamer, gtk4 and gtksourceview5 for Quartz from source"
    install_variant cairo +quartz
    install_variant pango +quartz
    # gtk4's media backend needs gstreamer-gl, which base builds only with +quartz.
    install_variant gstreamer1-gst-plugins-base +quartz
    install_variant gstreamer1-gst-plugins-bad +quartz
    install_variant gtk4 +quartz -x11
    install_variant gtksourceview5 +quartz -x11
    for port in $OPTIONAL_PORTS; do
        is_active "$port" || sudo port -N -b install "$port" \
            || note "no binary archive for $port; going on without it"
    done

    # A bare `port install` of a port installed with other variants asks for the default (+x11)
    # again; installed ports are left out.
    for port in $PORTS; do
        is_active "$port" || wanted="$wanted $port"
    done
    [[ -n "$wanted" ]] || return 0

    # -b takes binary archives only. A port that has none, or that a non-default variant in
    # variants.conf changes, builds from source in the second pass, and is named at the end.
    # shellcheck disable=SC2086 # word splitting of the port list is wanted
    if sudo port -N -b install $wanted; then
        return
    fi
    local from_source=""
    for port in $wanted; do
        sudo port -N -b install "$port" || from_source="$from_source $port"
    done
    if [[ -n "$from_source" ]]; then
        note "no binary archive for:$from_source. Building them from source"
        # shellcheck disable=SC2086
        sudo port -N install $from_source
        note "built from source:$from_source"
    fi
}

install_spelling() {
    if pkg-config --exists libspelling-1; then
        note "libspelling is installed"
        return
    fi
    local work="$SOURCE_ROOT/_macos/libspelling"
    local tarball="$work/libspelling-$SPELLING_VERSION.tar.xz"
    mkdir -p "$work"
    curl --proto '=https' --tlsv1.2 -fsSL -o "$tarball" \
        "https://download.gnome.org/sources/libspelling/0.4/libspelling-$SPELLING_VERSION.tar.xz"
    echo "$SPELLING_SHA256  $tarball" | shasum -a 256 -c - >/dev/null \
        || die "the libspelling download doesn't match its checksum"
    rm -rf "$work/src" "$work/build"
    mkdir -p "$work/src"
    tar -xJf "$tarball" -C "$work/src" --strip-components 1
    meson setup "$work/build" "$work/src" --prefix="$DEPS" --libdir=lib \
        --buildtype=release --wrap-mode=nofallback -Ddocs=false -Dsysprof=false -Dvapi=false -Dintrospection=disabled
    meson compile -C "$work/build"
    meson install -C "$work/build"
}

install_rust() {
    if ! command -v rustup >/dev/null; then
        # The toolchain itself comes on the first cargo call, from rust-toolchain.toml.
        curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
            | sh -s -- -y --profile minimal --default-toolchain none --no-modify-path
    fi
    # rustup before 1.28 can't install from the toolchain file; its cargo fetches it instead.
    (cd "$SOURCE_ROOT" && { rustup toolchain install 2>/dev/null || cargo --version; })
}

write_env() {
    mkdir -p "$(dirname "$ENV_FILE")"
    {
        echo "# Written by build-aux/macos/setup.sh. Source it in a new terminal."
        echo "export PATH=\"$HOME/.cargo/bin:$DEPS/bin:$PREFIX/bin:$PREFIX/sbin:\$PATH\""
        echo "export PKG_CONFIG_PATH=\"$DEPS/lib/pkgconfig\""
        if command -v sccache >/dev/null; then
            # sccache can't cache incremental builds.
            echo "export RUSTC_WRAPPER=sccache"
            echo "export CARGO_INCREMENTAL=0"
        fi
    } >"$ENV_FILE"
    # shellcheck source=/dev/null
    . "$ENV_FILE"
}

build_dev() {
    cd "$SOURCE_ROOT"
    meson setup _build -Dprofile=development -Dweb-embed=disabled --reconfigure 2>/dev/null \
        || meson setup _build -Dprofile=development -Dweb-embed=disabled
    # nice keeps the Mac usable during the long first compile.
    nice meson compile -C _build
    glib-compile-schemas --targetdir=_build/data data
}

if [[ -n "$MODE" && -f "$ENV_FILE" ]]; then
    # shellcheck source=/dev/null
    . "$ENV_FILE"
else
    install_ports
    install_spelling
    install_rust
    write_env
    note "dependencies are ready. In a new terminal: . $ENV_FILE"
fi

KEYRING="$HOME/Library/Application Support/Breve/test.keyring"
case "$MODE" in
    --build)
        build_dev
        note "built. Start it with: build-aux/macos/setup.sh --run"
        ;;
    --run)
        build_dev
        mkdir -p -m 700 "$(dirname "$KEYRING")"
        # Each rebuild is a new program to the keychain, which would ask every time. This file has
        # a fixed password: its tokens are plain text.
        BREVE_KEYRING_FILE="$KEYRING" XDG_DATA_DIRS="$DEPS/share:$PREFIX/share" GSETTINGS_SCHEMA_DIR="$SOURCE_ROOT/_build/data" \
            exec "$SOURCE_ROOT/_build/src/breve"
        ;;
    --bundle)
        BREVE_MACOS_PREFIX="$PREFIX" BREVE_MACOS_DEPS="$DEPS" "$SOURCE_ROOT/build-aux/macos/bundle.sh"
        ;;
esac
