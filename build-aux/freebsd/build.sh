#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Build and test Breve on FreeBSD, from the repository root. The FreeBSD CI job
# and build-aux/freebsd/vm.sh both run it inside the VM.
#
# Usage: build.sh [--build-only]
set -euo pipefail

# libintl of the ports, for gettext-sys with gettext-system.
export GETTEXT_DIR="${GETTEXT_DIR:-/usr/local}"
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"
export CARGO_PROFILE_TEST_DEBUG="${CARGO_PROFILE_TEST_DEBUG:-0}"
export PATH="$HOME/.cargo/bin:$PATH"

freebsd-version
pkg info -x '^(gtk4|libadwaita|glib|rust)-[0-9]' || true
df -h .
jobs="$(bash build-aux/build-jobs.sh)"
echo "jobs: $jobs"
# The test build compiles the lib, the bin and each test at once. A 6 GiB VM ran out of memory at 2
# jobs; it uses the app build's cap too.
export CARGO_BUILD_JOBS="$jobs" NEXTEST_TEST_THREADS="${NEXTEST_TEST_THREADS:-4}"

just build
[[ "${1:-}" == "--build-only" ]] && exit 0

# Plain cargo prints a compile error; nextest hides it behind its JSON.
cargo test --workspace --no-run
command -v cargo-nextest >/dev/null || cargo install --locked cargo-nextest
# The widget tests need a display. FreeBSD has Xvfb but no xvfb-run. -noreset keeps the server up
# between test processes, as the Linux recipes do. A VM killed mid-run leaves display 99's lock
# behind.
rm -f /tmp/.X99-lock /tmp/.X11-unix/X99
Xvfb :99 -screen 0 1920x1200x24 -noreset -nolisten tcp >/tmp/xvfb.log 2>&1 &
xvfb=$!
trap 'kill "$xvfb" 2>/dev/null' EXIT
for _ in $(seq 1 50); do [[ -S /tmp/.X11-unix/X99 ]] && break; sleep 0.1; done
[[ -S /tmp/.X11-unix/X99 ]] || { cat /tmp/xvfb.log >&2; echo "Xvfb did not start" >&2; exit 1; }
export DISPLAY=:99 GDK_BACKEND=x11
unset WAYLAND_DISPLAY
dbus-run-session -- cargo nextest run --no-fail-fast
