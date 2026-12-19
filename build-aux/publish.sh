#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Upload the newest _dist/<version>-<commit>/ as GitHub release v<version>.
# The tag must already be pushed. Builds read update.txt from the latest release.
set -euo pipefail

SOURCE_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
version="$(sed -n "s/^  version: '\(.*\)',$/\1/p" "$SOURCE_ROOT/meson.build" | head -n 1)"
[[ -n "$version" ]] || { echo "error: no version in meson.build" >&2; exit 1; }

cd "$SOURCE_ROOT"
commit="$(git rev-parse --short=8 "v$version^{commit}")" \
    || { echo "error: no tag v$version" >&2; exit 1; }
dir="_dist/$version-$commit/"
arm="_dist/$version-$commit-aarch64/"
[[ -d "$dir" ]] || { echo "error: no $dir; run just dist at v$version" >&2; exit 1; }
# aarch64 builds read the same update.txt and download Breve-aarch64.*, so a release without them
# sends those builds to a missing file. BREVE_NO_ARM=1 publishes x86_64 alone on purpose.
if [[ ! -d "$arm" && "${BREVE_NO_ARM:-}" != 1 ]]; then
    echo "error: no $arm; run just dist-arm at v$version, or set BREVE_NO_ARM=1" >&2
    exit 1
fi

# Each folder's sums must match its files, and a signature its sums.
check() {
    (cd "$1" && sha256sum --check --strict --quiet SHA256SUMS) \
        || { echo "error: $1 doesn't match its SHA256SUMS" >&2; exit 1; }
    if [[ -f "$1SHA256SUMS.asc" ]]; then
        gpg --batch --verify "$1SHA256SUMS.asc" "$1SHA256SUMS" \
            || { echo "error: bad signature in $1" >&2; exit 1; }
    fi
}
check "$dir"
assets=("$dir"Breve.flatpak "$dir"Breve.AppImage "$dir"update.txt "$dir"SHA256SUMS "$dir"INSTALL.txt)
[[ -f "${dir}SHA256SUMS.asc" ]] && assets+=("${dir}SHA256SUMS.asc")
if [[ -d "$arm" ]]; then
    check "$arm"
    if [[ -f "${arm}update.txt" ]] && ! cmp -s "${dir}update.txt" "${arm}update.txt"; then
        echo "error: ${dir}update.txt and ${arm}update.txt differ" >&2
        exit 1
    fi
    # Both folders name their sums SHA256SUMS; a release asset name must be unique.
    renamed="$(mktemp -d)"
    trap 'rm -rf "$renamed"' EXIT
    cp "$arm"SHA256SUMS "$renamed/SHA256SUMS-aarch64"
    assets+=("$arm"Breve-aarch64.flatpak "$arm"Breve-aarch64.AppImage "$renamed/SHA256SUMS-aarch64")
    if [[ -f "${arm}SHA256SUMS.asc" ]]; then
        cp "$arm"SHA256SUMS.asc "$renamed/SHA256SUMS-aarch64.asc"
        assets+=("$renamed/SHA256SUMS-aarch64.asc")
    fi
fi

# The notes come from the tag, so a later edit of the working tree can't change them.
notes="$(git show "v$version:CHANGELOG.md" | awk -v heading="## $version " '
    !done && index($0, heading) == 1 { found = 1; next }
    found && /^## / { found = 0; done = 1 }
    found && !done { print }
')"
[[ -n "$notes" ]] || { echo "error: no $version section in CHANGELOG.md at v$version" >&2; exit 1; }

# BREVE_RELEASE_DRAFT=1 keeps the release a draft, which releases/latest skips.
draft=()
[[ "${BREVE_RELEASE_DRAFT:-}" == 1 ]] && draft=(--draft)
gh release create "v$version" --verify-tag "${draft[@]}" --title "Breve $version" \
    --notes "$notes" "${assets[@]}"
