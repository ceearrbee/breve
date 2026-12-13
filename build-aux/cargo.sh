#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Meson-invoked wrapper that runs `cargo build` and copies the resulting binary
# or shared library to the path meson expects. Arguments are passed positionally
# from src/meson.build.
set -euo pipefail

BUILD_ROOT="$1"   # meson build root
SOURCE_ROOT="$2"  # project source root
OUTPUT="$3"       # path meson wants the binary at
BUILDTYPE="$4"    # "debug" or "release"
APP_BIN="$5"      # cargo binary name
TARGET_SYSTEM="${6:-host}"
TARGET_ARCH="${7:-host}"
FEATURES="${8:-}"     # comma-separated cargo features, or empty

# A build for this machine shares target/ with plain cargo; `just build` and `just check` compile
# each dependency once. A CARGO_TARGET_DIR from the environment wins: the AppImage container sets
# its own.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$SOURCE_ROOT/target}"
# cargo names a Windows binary with .exe.
[[ "$TARGET_SYSTEM" == windows ]] && APP_BIN="$APP_BIN.exe"
# A Flatpak or container build sets CARGO_HOME. A local build uses the user's, as plain `cargo`
# does; crate paths match and sccache hits.

if [[ "$BUILDTYPE" == "release" ]]; then
    # Size the build to the free memory, because thin LTO over the full dependency graph is what the
    # kernel kills first. build-jobs.sh explains why. BREVE_BUILD_JOBS, or an external
    # CARGO_BUILD_JOBS, overrides the guard.
    if [[ -z "${CARGO_BUILD_JOBS:-}" ]]; then
        CARGO_BUILD_JOBS="${BREVE_BUILD_JOBS:-$("$SOURCE_ROOT/build-aux/build-jobs.sh")}"
        export CARGO_BUILD_JOBS
        echo "• release build at ${CARGO_BUILD_JOBS} jobs (sized to the free memory)" >&2
    fi
    # `if ! cmd` gives $? = 0 in its branch: keep the status of cargo itself.
    status=0
    # A release builds from the lock file as it is, never with newer resolved versions.
    cargo build --manifest-path "$SOURCE_ROOT/Cargo.toml" --release --locked ${FEATURES:+--features "$FEATURES"} || status=$?
    if (( status != 0 )); then
        cat >&2 <<'MSG'

A "signal: 9, SIGKILL" above is the kernel out-of-memory killer, and not a
compile error. One rustc optimizes the whole dependency graph. Close what you
can and build again, or hold it to one job: BREVE_BUILD_JOBS=1
MSG
        exit "$status"
    fi
    cp "$CARGO_TARGET_DIR/release/$APP_BIN" "$OUTPUT"
else
    cargo build --manifest-path "$SOURCE_ROOT/Cargo.toml" ${FEATURES:+--features "$FEATURES"}
    cp "$CARGO_TARGET_DIR/debug/$APP_BIN" "$OUTPUT"
fi
