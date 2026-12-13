#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Build a release of Breve and pack it as a FreeBSD package, from the repository root, inside the VM
# (vm.sh dist runs it). The package lists its runtime dependencies (packages-runtime.txt); `pkg
# install ./file.pkg` fetches them. pkg's glib, icon and desktop triggers do the post-install.
#
# With BREVE_BAKE_GIF_KEYS=1 it reads the KLIPY key and then the GIPHY key from stdin, one per line,
# and build.rs seals them. No key reaches a command line or the log. Cargo keeps the value in
# build.rs's fingerprint under target/ in the VM, as on the host; `just freebsd-clean` deletes it.
#
# Output: _pkg/breve-<version>.pkg
set -euo pipefail

export GETTEXT_DIR="${GETTEXT_DIR:-/usr/local}"
export PATH="$HOME/.cargo/bin:$PATH"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
build=_build-pkg
stage="$PWD/_pkg-stage"
out="$PWD/_pkg"

bake=false
if [[ "${BREVE_BAKE_GIF_KEYS:-0}" == 1 ]]; then
    IFS= read -r KLIPY_API_KEY || true
    IFS= read -r GIPHY_API_KEY || true
    export KLIPY_API_KEY GIPHY_API_KEY
    bake=true
fi
CARGO_BUILD_JOBS="$(bash build-aux/build-jobs.sh)"
export CARGO_BUILD_JOBS

opts=(-Dprofile=default --prefix=/usr/local -Dbake-gif-keys="$bake" -Dweb-embed=disabled)
if [[ -d "$build" ]]; then meson setup --reconfigure "$build" "${opts[@]}"; else meson setup "$build" "${opts[@]}"; fi
meson compile -C "$build"
rm -rf "$stage" "$out"
# With DESTDIR set, meson skips gnome.post_install; the pkg triggers run it.
DESTDIR="$stage" meson install -C "$build" --no-rebuild --quiet

version="$(sed -n "s/^  version: '\(.*\)',$/\1/p" meson.build | head -n 1)"
major="$(freebsd-version -u | cut -d. -f1)"
mkdir -p "$out"
# pkg query skips a name that isn't installed, which would drop a dependency without a word.
# shellcheck disable=SC2046
pkg info -e $(grep -v '^#' "$here/packages-runtime.txt")
{
    cat <<EOF
name: breve
version: "$version"
origin: net-im/breve
comment: "Instant messenger for Matrix"
desc: "Breve is an instant messenger for Matrix, for the GNOME desktop."
maintainer: "hello@breve.im"
www: "https://breve.im/"
prefix: /usr/local
abi: "FreeBSD:$major:amd64"
licenselogic: single
licenses: [AGPLv3]
deps: {
EOF
    # shellcheck disable=SC2046
    pkg query '  %n: { origin: "%o", version: "%v" }' $(grep -v '^#' "$here/packages-runtime.txt")
    echo '}'
} > "$out/manifest.ucl"
(cd "$stage" && find . \( -type f -o -type l \) | sed 's|^\.||' | sort) > "$out/plist"
pkg create -M "$out/manifest.ucl" -p "$out/plist" -r "$stage" -o "$out"
ls -l "$out"/breve-*.pkg
