#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Source this file. It finds the podman that runs a container, and it converts a folder path to the
# form that podman reads. In a distrobox or toolbox, the host's podman runs the container, and it
# reads host paths: a distrobox sees the host at /run/host.
#
# It sets `podman`, an array that holds the command, and `host_path`, a function.

if command -v podman >/dev/null; then
    podman=(podman)
elif command -v distrobox-host-exec >/dev/null; then
    podman=(distrobox-host-exec podman)
elif command -v flatpak-spawn >/dev/null; then
    podman=(flatpak-spawn --host podman)
else
    echo "error: need podman. Without it, run build-aux/appimage/build.sh on a" >&2
    echo "       Fedora 43 host." >&2
    exit 1
fi

host_path() { # path
    local path
    path="$(cd "$1" && pwd -P)"
    if [[ "${podman[0]}" != podman ]]; then
        while [[ "$path" == /run/host/* ]]; do path="${path#/run/host}"; done
    fi
    printf '%s\n' "$path"
}
