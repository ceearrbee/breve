#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Run build.sh in the container of Containerfile; the glibc that ships in the AppImage comes from
# the image and not from this machine. Needs podman. In a distrobox or toolbox, the host's podman
# runs the container.
#
# APPIMAGE_ARCH=aarch64 builds for ARM in the arm64 image. On another arch, qemu-user-static runs
# the image; the build is many times slower.
#
# Usage:  [APPIMAGE_ARCH=aarch64] build-aux/appimage/container.sh
# Output: _appimage/Breve-<arch>.AppImage
set -euo pipefail

SOURCE_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)"
ARCH="${APPIMAGE_ARCH:-$(uname -m)}"
case "$ARCH" in
    x86_64) platform=linux/amd64 suffix="" ;;
    aarch64) platform=linux/arm64 suffix="-aarch64" ;;
    *) echo "error: the arch is x86_64 or aarch64, not $ARCH" >&2; exit 1 ;;
esac
IMAGE="localhost/breve-appimage:fedora-43$suffix"

# shellcheck source=podman.sh
source "$SOURCE_ROOT/build-aux/appimage/podman.sh"
host_root="$(host_path "$SOURCE_ROOT")"

"${podman[@]}" build --platform "$platform" --tag "$IMAGE" \
    --file "$host_root/build-aux/appimage/Containerfile" "$host_root/build-aux/appimage"

# The build folder is separate from the one a build on this machine uses: its objects must link
# against the image's glibc. `label=disable` reads the checkout without relabeling each file in it.
# A key in the environment is passed as a podman argument, which `ps` on the host shows: prefer a
# key file in the checkout, which build.rs reads in the container.
env_args=(--env "APPIMAGE_BUILD_DIR=/src/_appimage/build-fedora-43$suffix"
    --env "BREVE_BAKE_GIF_KEYS=${BREVE_BAKE_GIF_KEYS:-${BREVE_BAKE_GIF_KEY:-0}}")
for name in KLIPY_API_KEY GIPHY_API_KEY APPIMAGE_GLIBC_MAX CARGO_BUILD_JOBS \
    CARGO_PROFILE_RELEASE_LTO; do
    if [[ -n "${!name:-}" ]]; then env_args+=(--env "$name=${!name}"); fi
done
"${podman[@]}" run --rm --platform "$platform" --security-opt label=disable \
    --volume "$host_root:/src" --workdir /src "${env_args[@]}" \
    "$IMAGE" nice -n "${APPIMAGE_NICE:-19}" build-aux/appimage/build.sh
