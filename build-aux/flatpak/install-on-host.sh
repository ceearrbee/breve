#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Install the flatpak from `just flatpak` on the host too, when the build ran in a toolbox or
# distrobox. The host desktop reads only the host's flatpak installs; a build inside a container
# shows no launcher there.
#
# Usage: install-on-host.sh <repo> <app-id>
# Outside a container it does nothing, because flatpak-builder installed it.
set -euo pipefail

repo="${1:?usage: install-on-host.sh <repo> <app-id>}"
app_id="${2:?usage: install-on-host.sh <repo> <app-id>}"

if [[ ! -e /run/.containerenv && ! -e /run/.toolboxenv ]]; then
    exit 0
fi

# A toolbox shows the host under /run/host. The host has no such folder.
path="$(realpath "$repo")"
path="${path#/run/host}"

# The command that runs a command on the host.
if command -v distrobox-host-exec >/dev/null; then
    host=(distrobox-host-exec)
elif command -v host-spawn >/dev/null; then
    host=(host-spawn)
elif command -v flatpak-spawn >/dev/null; then
    host=(flatpak-spawn --host)
else
    echo "• no command reaches the host. On the host, run:" >&2
    echo "  flatpak --user install --reinstall $path $app_id" >&2
    exit 0
fi

# One remote names the repo; a second build updates the app in place. A reinstall takes the app
# away first, and flatpak's trash refuses a second copy of a commit that a running app still holds.
remote=breve-local
url="file://$path"
"${host[@]}" flatpak --user remote-add --if-not-exists --no-gpg-verify "$remote" "$url"
"${host[@]}" flatpak --user remote-modify --url="$url" "$remote"
origin="$("${host[@]}" flatpak --user info --show-origin "$app_id" 2>/dev/null || true)"
if [[ "$origin" == "$remote" ]]; then
    "${host[@]}" flatpak --user update -y --noninteractive "$app_id"
else
    "${host[@]}" flatpak --user install -y --noninteractive --reinstall "$remote" "$app_id"
fi
echo "• installed on the host too: $app_id"
