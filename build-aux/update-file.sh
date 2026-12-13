#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Write the update file that a published build reads every hour: the version and build stamp on line
# 1, like `0.1.93.1792700000`, followed by the release summary from CHANGELOG.md. See
# src/shell/updates.rs.
#
# Usage:  build-aux/update-file.sh <output file>
set -euo pipefail

SOURCE_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
out="${1:?usage: update-file.sh <output file>}"

version="$(sed -n "s/^  version: '\(.*\)',$/\1/p" "$SOURCE_ROOT/meson.build" | head -n 1)"
[[ -n "$version" ]] || { echo "error: no version in meson.build" >&2; exit 1; }
stamp="$(cat "$SOURCE_ROOT/build-stamp" 2>/dev/null || true)"
[[ "$stamp" =~ ^[0-9]+$ ]] || { echo "error: no build stamp: run just stamp, then build" >&2; exit 1; }

# The first line of text under this version's heading.
summary="$(awk -v heading="## $version " '
    index($0, heading) == 1 { found = 1; next }
    found && /^## / { exit }
    found && NF { print; exit }
' "$SOURCE_ROOT/CHANGELOG.md")"

{
    printf '%s.%s\n' "$version" "$stamp"
    [[ -z "$summary" ]] || printf '%s\n' "$summary"
} > "$out"
