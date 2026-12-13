#!/bin/sh
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Copy the inputs of build-aux/site.sh into DEST, a clone of the public repository, at the same
# paths. The Pages workflow there builds and deploys the site. Commit and push in DEST by hand.
set -eu

# Every file the site build reads. A new input of site.sh goes here too.
DIRS="site help/C LICENSES"
FILES="
build-aux/site.sh
build-aux/manual-search.py
.github/workflows/pages.yml
REUSE.toml
data/icons/hicolor/scalable/apps/io.github.ceearrbee.Breve.svg
data/screenshots/conversation-light.png
data/screenshots/conversation-dark.png
data/screenshots/home-light.png
data/screenshots/home-dark.png
"
for name in buddy-list one-window list-switches home; do
    FILES="$FILES src/pictures/layout-$name.png src/pictures/dark/layout-$name.png"
done

root=$(cd "$(dirname "$0")/.." && pwd)
dest=${1:?usage: site-export.sh DEST}
[ -d "$dest/.git" ] || { echo "site-export.sh: $dest is not a git clone" >&2; exit 2; }
dest=$(cd "$dest" && pwd)
# -ef compares the inode; a bind mount or symlink of this checkout also fails.
if [ "$dest" -ef "$root" ]; then echo "site-export.sh: DEST is this repository" >&2; exit 2; fi
# --delete below would wipe another repository's site/; only a clone of the public one passes.
case $(git -C "$dest" remote get-url origin 2> /dev/null) in
    git@github.com:ceearrbee/Breve | git@github.com:ceearrbee/Breve.git) ;;
    https://github.com/ceearrbee/Breve | https://github.com/ceearrbee/Breve.git) ;;
    *) echo "site-export.sh: origin of $dest is not github.com/ceearrbee/Breve" >&2; exit 2 ;;
esac
# A copy of the full source passes the origin check; it has Cargo.toml.
if [ -e "$dest/Cargo.toml" ]; then echo "site-export.sh: $dest holds the full source" >&2; exit 2; fi

for dir in $DIRS; do
    mkdir -p "$dest/$dir"
    # --delete drops a removed post or page; the excludes are build output and editor files.
    rsync -a --delete --exclude /public/ --exclude /resources/ --exclude .hugo_build.lock \
        --exclude '.#*' --exclude '*~' --exclude '#*#' "$root/$dir/" "$dest/$dir/"
done
for file in $FILES; do
    mkdir -p "$dest/$(dirname "$file")"
    cp -p "$root/$file" "$dest/$file"
done
# Build the copy; an input missing from the lists fails here and not in CI.
check=$(mktemp -d)
trap 'rm -rf "$check"' EXIT
sh "$dest/build-aux/site.sh" "$check/_site" > /dev/null
echo "$dest"
