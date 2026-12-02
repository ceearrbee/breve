#!/bin/sh
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Assemble the web site in $1 (default _site/): Hugo builds News from site/content/news/ and copies
# the hand-written pages of site/ with their pictures (site/pictures, from `just site-pictures`);
# then the icon, and the pictures that other renderers draw:
# a conversation from `just screenshots`, the Classic layout from `just layout-pictures`, and the
# manual's figures from `just help-figures`. Fails on a local link that points to no file.
# A new input also goes in the lists of build-aux/site-export.sh.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out=${1:-"$root/_site"}
# Hugo resolves a relative destination against site/.
case $out in /*) ;; *) out="$PWD/$out" ;; esac
out=${out%/}
case $(basename "$out") in
    _site | _site-*) ;;
    *) echo "site.sh: refusing to replace $out; name the folder _site..." >&2; exit 2 ;;
esac

if ! command -v hugo > /dev/null; then
    echo "site.sh: hugo is missing; install it (dnf install hugo)" >&2
    exit 2
fi
rm -rf "$out"
trap 'rm -f "$root/site/.hugo_build.lock"' EXIT
# BREVE_SITE_DRAFTS=1 (just site-live) also builds draft posts; the published site never has them.
drafts=; [ "${BREVE_SITE_DRAFTS:-}" = 1 ] && drafts=--buildDrafts
hugo --source "$root/site" --destination "$out" --logLevel warn --cleanDestinationDir $drafts > /dev/null
mkdir -p "$out/img/dark"
cp "$root/data/icons/hicolor/scalable/apps/io.github.ceearrbee.Breve.svg" "$out/icon.svg"
cp "$root/data/screenshots/conversation-light.png" "$out/img/conversation.png"
cp "$root/data/screenshots/conversation-dark.png" "$out/img/dark/conversation.png"
cp "$root/src/pictures/layout-buddy-list.png" "$out/img/classic.png"
cp "$root/src/pictures/dark/layout-buddy-list.png" "$out/img/dark/classic.png"
cp "$root/data/screenshots/home-light.png" "$out/img/home.png"
cp "$root/data/screenshots/home-dark.png" "$out/img/dark/home.png"
mkdir -p "$out/img/layouts/dark"
for name in one-window list-switches home; do
    cp "$root/src/pictures/layout-$name.png" "$out/img/layouts/$name.png"
    cp "$root/src/pictures/dark/layout-$name.png" "$out/img/layouts/dark/$name.png"
done

# The manual: help/C/, the text that F1 opens, as web pages with the bar of the site. site.js
# swaps each figure for its dark copy in the dark style.
if ! command -v yelp-build > /dev/null; then
    echo "site.sh: yelp-build is missing; install yelp-tools" >&2
    exit 2
fi
# The app's manual window files each page under a group of index.page; Mallard lists a section's
# topics only from links to that section, so a copy points each group at its section.
pages=$(mktemp -d)
trap 'rm -f "$root/site/.hugo_build.lock"; rm -rf "$pages"' EXIT
cp "$root"/help/C/*.page "$pages/"
sed -i -e 's/xref="index" group="first"/xref="index#start"/' -e 's/xref="index" group="daily"/xref="index#use"/' \
    -e 's/xref="index" group="care"/xref="index#care"/' "$pages"/*.page
mkdir -p "$out/manual"
yelp-build html -x "$root/site/manual-theme/site.xsl" -p "$root/help/C" -o "$out/manual/" "$pages"/*.page
cp "$root/site/manual-theme/manual.css" "$out/manual/"
# Yelp's stylesheet sets light colors only; manual.css styles the pages instead.
rm "$out/manual/C.css"
sed -i -e '/<link rel="stylesheet" type="text\/css" href="C.css">/d' \
    -e 's/^<html>$/<html lang="en">/' \
    -e 's/<span class="desc"> — /<span class="desc">/g' "$out"/manual/*.html
python3 "$root/build-aux/manual-search.py" "$out/manual"
mkdir -p "$out/manual/figures/dark"
cp "$root"/help/C/figures/dark/*.png "$out/manual/figures/dark/"

# The manual's pictures that the features page shows.
mkdir -p "$out/img/figures/dark"
for name in tabs threads expression fold profile verification room-settings appearance panels first-steps; do
    cp "$root/help/C/figures/$name.png" "$out/img/figures/"
    cp "$root/help/C/figures/dark/$name.png" "$out/img/figures/dark/"
done

# Each local src and href must name a file, and a #fragment must match an id on that page. A link
# that starts with / would miss the /Breve/ prefix of the host, so it fails. One reference per
# line, so a space in a name doesn't split it.
missing=0
html=$(find "$out" -name '*.html' | sort)
while IFS= read -r page; do
    name=${page#"$out"/}
    refs=$(grep -oE '(src|href)="[^":]*"' "$page" | sed -E 's/^[a-z]+="(.*)"$/\1/')
    while IFS= read -r ref; do
        [ -n "$ref" ] || continue
        case $ref in //*) continue ;; esac
        file=${ref%%#*}
        file=$(printf '%s' "${file%%\?*}" | sed 's/%20/ /g')
        fragment=""
        case $ref in *"#"*) fragment=${ref#*#} ;; esac
        case $file in
            /*) printf '%s: %s starts with /; use a relative link\n' "$name" "$ref" >&2; missing=1; continue ;;
            "" | ./) target=$page ;;
            *) target="$(dirname "$page")/$file" ;;
        esac
        [ -d "$target" ] && target="$target/index.html"
        if [ ! -e "$target" ]; then
            printf '%s: missing %s\n' "$name" "$file" >&2
            missing=1
        elif [ -n "$fragment" ] && ! grep -q "id=\"$fragment\"" "$target"; then
            printf '%s: no id %s in %s\n' "$name" "$fragment" "${target#"$out"/}" >&2
            missing=1
        fi
    done <<EOF_REFS
$refs
EOF_REFS
done <<EOF_PAGES
$html
EOF_PAGES
[ "$missing" -eq 0 ] || exit 1
echo "$out"
