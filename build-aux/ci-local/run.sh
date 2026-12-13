#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Runs the check job of .github/workflows/ci.yml in its Fedora 43 container, on the working tree
# as it is: tracked files plus untracked files that git doesn't ignore. The container gets 4 CPUs
# and 16 GB, as the runner has. Needs podman; in a toolbox, the host's podman runs it.
#
# The build output stays in the podman volume breve-ci-local between runs, and the crate cache in
# breve-ci-local-cargo, outside the tree as in CI. `podman volume rm` of both starts clean.
#
# Usage:  build-aux/ci-local/run.sh
set -euo pipefail

SOURCE_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)"
IMAGE="localhost/breve-ci-local:fedora-43"
VOLUME="breve-ci-local"
CARGO_VOLUME="breve-ci-local-cargo"

# shellcheck source=../appimage/podman.sh
source "$SOURCE_ROOT/build-aux/appimage/podman.sh"
host_root="$(host_path "$SOURCE_ROOT")"

# The words after `dnf -y install` in ci.yml, up to the blank line that ends the step.
packages="$(awk '
    /dnf -y install/ { on = 1; sub(/.*dnf -y install/, "") }
    on && /^[[:space:]]*$/ { exit }
    on { gsub(/--[a-z_-]+=[^[:space:]]+/, ""); printf "%s ", $0 }
' "$SOURCE_ROOT/.github/workflows/ci.yml" | tr -s '[:space:]' ' ')"
rust="$(sed -nE 's/^channel = "([^"]+)"/\1/p' "$SOURCE_ROOT/rust-toolchain.toml")"
if [[ -z "${packages// /}" || -z "$rust" ]]; then
    echo "error: no package list in ci.yml or no channel in rust-toolchain.toml" >&2
    exit 1
fi

"${podman[@]}" build --tag "$IMAGE" --build-arg "PACKAGES=$packages" --build-arg "RUST=$rust" \
    --file "$host_root/build-aux/ci-local/Containerfile" "$host_root/build-aux/ci-local"

# The file list comes from git on this side, which reads the user's global excludes. The script
# copies the tree into the volume, keeping target/ and _build/, and deletes the
# files that the tree no longer has. Then the steps of the check job, in their order.
script='
set -euo pipefail
sort > /tmp/want
cd /src
rsync -a --ignore-missing-args --files-from=/tmp/want /src/ /work/
rsync -a --delete /src/.git/ /work/.git/
cd /work
find . \( -path ./target -o -path ./_build -o -path ./.git \) -prune \
    -o -type f -print | sed "s|^\./||" | sort | comm -23 - /tmp/want | xargs -r -d "\n" rm -f
# On the runner, uid 1001 owns the checkout and HOME (mode 755), and root writes the build output.
find . \( -path ./target -o -path ./_build \) -prune -o -exec chown 1001:1001 {} +
mkdir -p "$HOME" && chown 1001:1001 "$HOME" && chmod 755 "$HOME"
git config --global --add safe.directory /work
just build
mkdir -p "$HOME/.cache" "$HOME/.config" "$HOME/.local/share" "$HOME/.npm"
capsh --inh= --drop=cap_dac_override,cap_dac_read_search -- \
    -c "xvfb-run -a dbus-run-session -- just check"
just validate
'
git -C "$SOURCE_ROOT" ls-files -co --exclude-standard \
    | "${podman[@]}" run --rm --interactive --security-opt label=disable --cpus 4 --memory 16g --memory-swap 20g \
    --volume "$host_root:/src:ro" --volume "$VOLUME:/work" --volume "$CARGO_VOLUME:/cargo-home" \
    --workdir /work --env HOME=/github/home --env CARGO_HOME=/cargo-home --env CARGO_PROFILE_DEV_DEBUG=0 \
    --env CARGO_PROFILE_TEST_DEBUG=0 --env CARGO_BUILD_JOBS=2 --env BREVE_REQUIRE_GTK=1 --env BREVE_REQUIRE_MEDIA=1 \
    --env BREVE_REQUIRE_MODE_BITS=1 --env CI=true \
    "$IMAGE" bash -c "$script"
