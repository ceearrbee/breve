#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Put the latest Flatpak and AppImage builds in one folder to hand to someone or to publish:
# _dist/<version>-<commit>/, with the update file, the SHA-256 sum of each file and a note on how to
# install it. The file names carry no version; the address that a build links to stays valid.
# `just dist` runs the Flatpak and AppImage builds first.
#
# The Flatpak goes out as a single-file bundle of _flatpak-repo. The bundle names Flathub as the
# source of the GNOME runtime; Flatpak installs the runtime if the machine lacks it. A bundle
# gets no updates: a newer file installs over the old one.
#
# DIST_ARCH=aarch64 packages the ARM builds from `just dist-arm` instead, under the names that an
# ARM build links to: _dist/<version>-<commit>-aarch64/, with Breve-aarch64.flatpak and
# Breve-aarch64.AppImage.
#
# Usage:  [DIST_ARCH=aarch64] build-aux/dist.sh
# Output: _dist/<version>-<commit>/{Breve.flatpak,Breve.AppImage,update.txt}
set -euo pipefail

SOURCE_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
APP_ID="io.github.ceearrbee.Breve"
ARCH="${DIST_ARCH:-$(uname -m)}"
case "$ARCH" in
    x86_64) suffix="" ;;
    aarch64) suffix="-aarch64" ;;
    *) echo "error: the arch is x86_64 or aarch64, not $ARCH" >&2; exit 1 ;;
esac
FLATPAK_BUILD="$SOURCE_ROOT/_flatpak-build$suffix"
REPO="$SOURCE_ROOT/_flatpak-repo"
APPIMAGE="$SOURCE_ROOT/_appimage/Breve-$ARCH.AppImage"
RUNTIME_REPO="https://dl.flathub.org/repo/flathub.flatpakrepo"

cd "$SOURCE_ROOT"
version="$(sed -n "s/^  version: '\(.*\)',$/\1/p" meson.build | head -n 1)"
[[ -n "$version" ]] || { echo "error: no version in meson.build" >&2; exit 1; }
# Two builds can share one version; the commit identifies the build. Both builds copy the working
# tree, and an uncommitted change marks the build.
commit="$(git rev-parse --short=8 HEAD)"
[[ -z "$(git status --porcelain)" ]] || commit="$commit-dirty"
name="Breve$suffix"
out="$SOURCE_ROOT/_dist/$version-$commit$suffix"

[[ -d "$REPO" ]] || { echo "error: no Flatpak repository at $REPO: run just flatpak" >&2; exit 1; }
[[ -f "$APPIMAGE" ]] || { echo "error: no AppImage at $APPIMAGE: run just appimage" >&2; exit 1; }

# A plain-text key means the seal in build.rs failed.
build-aux/gif-keys-check.sh "$FLATPAK_BUILD/files/bin/breve"
# The AppImage build deletes its AppDir; the binary is extracted from the squashfs. The squashfs
# starts where the ELF runtime ends: an ELF64 file's section header table is its last part. No
# runtime runs; an aarch64 one works too.
command -v unsquashfs >/dev/null || { echo "error: no unsquashfs: install squashfs-tools" >&2; exit 1; }
shoff="$(od -An -t u8 -j 40 -N 8 "$APPIMAGE" | tr -d ' ')"
shentsize="$(od -An -t u2 -j 58 -N 2 "$APPIMAGE" | tr -d ' ')"
shnum="$(od -An -t u2 -j 60 -N 2 "$APPIMAGE" | tr -d ' ')"
unpacked="$(mktemp -d)"
trap 'rm -rf "$unpacked"' EXIT
unsquashfs -q -n -no-xattrs -o "$((shoff + shentsize * shnum))" \
    -d "$unpacked/root" "$APPIMAGE" shared/bin/breve >/dev/null
build-aux/gif-keys-check.sh "$unpacked/root/shared/bin/breve"

mkdir -p "$out"
flatpak build-bundle --arch="$ARCH" --runtime-repo="$RUNTIME_REPO" \
    "$REPO" "$out/$name.flatpak" "$APP_ID" master
cp --reflink=auto "$APPIMAGE" "$out/$name.AppImage"
files=("$name.flatpak" "$name.AppImage")
build-aux/update-file.sh "$out/update.txt"
# Only x86_64 uploads update.txt to the release, so SHA256SUMS-aarch64 omits it.
if [[ "$ARCH" == x86_64 ]]; then
    files+=("update.txt")
fi
(cd "$out" && sha256sum "${files[@]}" > SHA256SUMS)
# If BREVE_SIGN_KEY names a key, gpg signs the sums: a reader checks the signature, then the sums.
# Without a key, the sums are unsigned.
if [[ -n "${BREVE_SIGN_KEY:-}" ]]; then
    gpg --batch --yes --local-user "$BREVE_SIGN_KEY" --armor \
        --output "$out/SHA256SUMS.asc" --detach-sign "$out/SHA256SUMS"
    echo "• signed SHA256SUMS with $BREVE_SIGN_KEY"
else
    # A signature from an earlier run doesn't match these sums.
    rm -f "$out/SHA256SUMS.asc"
fi

cat > "$out/INSTALL.txt" <<EOF
Breve $version, instant messenger for Matrix
Build $commit, for Linux on $ARCH.

This folder holds the same application for Linux in two forms. Install one
of them.


THE FLATPAK (RECOMMENDED)

1. Install the file:

     flatpak install --user $name.flatpak

   If your computer does not have the GNOME 51 runtime, Flatpak gets it
   from Flathub.

2. Start Breve from the application list of your desktop, or run:

     flatpak run $APP_ID

To install a newer file, close Breve. Then run:

     flatpak install --user --reinstall <newer file>.flatpak

Your account and your settings stay.

To get updates with your other apps, install from the Breve repository
instead:

     flatpak install --user https://breve.im/breve.flatpakref


THE APPIMAGE

1. Let the file run as a program:

     chmod +x $name.AppImage

2. Run it:

     ./$name.AppImage

   If your computer does not have FUSE, run:

     ./$name.AppImage --appimage-extract-and-run


CHECK THE FILES
EOF

if [[ -f "$out/SHA256SUMS.asc" ]]; then
    fingerprint="$(gpg --with-colons --fingerprint "$BREVE_SIGN_KEY" | awk -F: '/^fpr/ { print $10; exit }')"
    cat >> "$out/INSTALL.txt" <<EOF

1. Get the signing key, and check that its fingerprint is $fingerprint:

     gpg --fetch-keys https://breve.im/breve.asc

   Then check the signature of the sums:

     gpg --verify SHA256SUMS.asc SHA256SUMS

2. Check the files:

     sha256sum -c SHA256SUMS
EOF
else
    cat >> "$out/INSTALL.txt" <<EOF

     sha256sum -c SHA256SUMS
EOF
fi

echo "✓ $out"
ls -lh "$out"
