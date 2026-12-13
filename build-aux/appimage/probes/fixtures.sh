#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Make one small picture of each format that glycin decodes, for smoke.sh: JPEG,
# PNG, GIF (two frames), WebP, TIFF, AVIF, JPEG XL, SVG and BMP. The files are
# 64x48 pixels. No file is kept in the repository: the build host makes them.
#
# HEIC (HEVC) is not here. Fedora has no HEVC encoder or decoder, and glycin-heif
# reads AVIF and HEIC through the same code.
#
# Usage:  fixtures.sh <output folder>
set -euo pipefail

out="${1:?usage: fixtures.sh <output folder>}"
for tool in magick cjxl heif-enc; do
    command -v "$tool" >/dev/null || {
        echo "error: need $tool (dnf install ImageMagick libjxl-utils libheif-tools)" >&2
        exit 1
    }
done
rm -rf "$out"
mkdir -p "$out"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

magick -size 64x48 gradient:'#d33-#33d' "$work/base.png"
cp "$work/base.png" "$out/t.png"
magick "$work/base.png" "$out/t.jpg"
magick "$work/base.png" "$out/t.tiff"
magick "$work/base.png" "$out/t.webp"
magick "$work/base.png" "$out/t.bmp"
magick "$work/base.png" \( "$work/base.png" -negate \) -delay 20 -loop 0 "$out/t.gif"
cjxl "$work/base.png" "$out/t.jxl" >/dev/null 2>&1
heif-enc -A "$work/base.png" -o "$out/t.avif" >/dev/null 2>&1
cat > "$out/t.svg" <<'SVG'
<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48"><rect width="64" height="48" fill="#3a3"/><text x="4" y="30" font-size="16" font-family="sans-serif">Ab</text></svg>
SVG
# Each file must have the format its name says. Otherwise the test would pass for a picture that
# glycin never decodes (ImageMagick writes PNG for a format it can't encode).
check() { # file, text that file(1) must print
    file -b "$out/$1" | grep -q "$2" || {
        echo "error: $1 is not $2: $(file -b "$out/$1")" >&2
        exit 1
    }
}
check t.png 'PNG image'
check t.jpg 'JPEG image'
check t.tiff 'TIFF image'
check t.webp 'Web/P image'
check t.bmp 'PC bitmap'
check t.gif 'GIF image'
check t.jxl 'JPEG XL'
check t.avif 'AVIF'
check t.svg 'SVG'
