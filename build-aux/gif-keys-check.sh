#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Fail when a binary contains a GIF key in plain text. build.rs seals a baked key; a plain copy
# means the seal failed. The keys come from the variables or key files that build.rs reads. No key
# reaches the output or the command line of any process: grep reads the key from a pipe.
#
# Usage:  build-aux/gif-keys-check.sh <binary>
# Search the unpacked binary: an AppImage or an APK compresses it.
set -euo pipefail

SOURCE_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
binary="${1:?usage: gif-keys-check.sh <binary>}"
[[ -f "$binary" ]] || { echo "error: no file at $binary" >&2; exit 1; }

checked=0
for pair in KLIPY_API_KEY:.klipy GIPHY_API_KEY:.giphy; do
    variable="${pair%%:*}"
    file="$SOURCE_ROOT/${pair#*:}"
    key="${!variable:-}"
    if [[ -z "$key" && -f "$file" ]]; then
        key="$(tr -d '[:space:]' < "$file")"
    fi
    [[ -n "$key" ]] || continue
    checked=$((checked + 1))
    if grep -qaF -f <(printf '%s\n' "$key") -- "$binary"; then
        echo "error: $binary holds the key of $variable in plain text" >&2
        exit 1
    fi
done
if [[ "$checked" -eq 0 ]]; then
    echo "• no GIF key to look for"
else
    echo "• no plain GIF key in $(basename "$binary") ($checked checked)"
fi
