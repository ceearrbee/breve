#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Test the AppImage on older distributions. Each image (Ubuntu 24.04 and Ubuntu 22.04 by default,
# glibc 2.39 and 2.35; Linux Mint 22.1 and 21.3 also work) gets two podman containers. The AppImage
# runs with `--appimage-extract-and-run`; no FUSE is needed.
#
# Container 1 has three parts.
#
#  1. Start. Xvfb, a session bus and a keyring. The start passes when the log
#     holds "no saved session" (src/application/restore.rs logs it at the info
#     level when a start finds no session) and the log shows no loader error and
#     no crash. The script ends the app a few seconds after that line, and this
#     kill is not a failure.
#  2. Pictures. The script extracts the AppImage, puts the probe from
#     build-aux/appimage/probes in a copy of the AppDir, and decodes one picture of
#     each format that glycin reads (JPEG, PNG, GIF, WebP, TIFF, AVIF, JPEG XL,
#     SVG, BMP). With no bubblewrap on the machine, the loaders must run without
#     a sandbox. After `apt install bubblewrap`, each of the four loaders must run
#     in a sandbox: its own user namespace and pid namespace, a seccomp filter,
#     and no_new_privs. The probe reads these from /proc; it checks the actual
#     sandbox and doesn't trust a log line.
#  3. Desktop features, through the same copy: spell check (the machine's
#     hunspell-en-us), fonts (the machine's color emoji font), the sound of a cue
#     and the recorder chain, GSettings through dconf (a value must survive a new
#     process), and the environment of an application that Breve starts.
#
# Container 2 has bubblewrap and a seccomp profile that refuses the user namespace, like a kernel
# that disallows it. Glycin must see that bubblewrap fails, and it must run the loaders without a
# sandbox. All pictures must decode.
#
# A container holds only what a test needs. The AppImage's libraries are not installed. The AppImage
# must find each one in itself, or on a plain desktop: the machine gives it the graphics drivers and
# nothing else. The test has no GPU; it doesn't test a hardware driver. The kernel is the one
# from the host that runs podman; the test shows each release's userland, not its kernel (Ubuntu
# 24.04's AppArmor rule for user namespaces is not tested).
#
# Usage:  build-aux/appimage/smoke.sh [AppImage [image...]]
# Needs:  podman and network access (to pull the images and to install packages),
#         and the folder _appimage/probes that `just appimage` makes
# Env:    SMOKE_WAIT  seconds to wait for the start line (default 90)
set -euo pipefail

SOURCE_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)"
APPIMAGE="${1:-$SOURCE_ROOT/_appimage/Breve-$(uname -m).AppImage}"
[[ $# -gt 0 ]] && shift
IMAGES=("$@")
[[ ${#IMAGES[@]} -gt 0 ]] || IMAGES=(docker.io/library/ubuntu:24.04 docker.io/library/ubuntu:22.04)
[[ -f "$APPIMAGE" ]] || { echo "error: no AppImage at $APPIMAGE. Run just appimage first." >&2; exit 1; }
PROBE_DIR="$(dirname "$APPIMAGE")/probes"
[[ -x "$PROBE_DIR/desktopprobe" && -d "$PROBE_DIR/fixtures" ]] \
    || { echo "error: no probe in $PROBE_DIR. Run just appimage first." >&2; exit 1; }

# shellcheck source=podman.sh
source "$SOURCE_ROOT/build-aux/appimage/podman.sh"
host_dir="$(host_path "$(dirname "$APPIMAGE")")"

# The seccomp profile for container 2 refuses the user namespace: unshare and clone with
# CLONE_NEWUSER fail, and clone3 reports ENOSYS; glibc falls back to clone.
PROFILE="$(host_path "$SOURCE_ROOT/build-aux/appimage/probes")/no-userns.seccomp.json"

# The script of one container. It exits with status 0 for a pass, 1 for a fail and 3 where the
# container could not be set up. SMOKE_PART is "main" or "blocked".
read -r -d '' INSIDE <<'INSIDE' || true
set -u
export DEBIAN_FRONTEND=noninteractive
status=0
fail() { echo "FAIL: $*"; status=1; }
pass() { echo "PASS: $*"; }
setup() { apt-get install -y -qq --no-install-recommends "$@" >/dev/null || exit 3; }
apt-get update -qq >/dev/null || exit 3
. /etc/os-release
echo "== $PRETTY_NAME, $(ldd --version | head -1)"
export HOME=/tmp/home
mkdir -p "$HOME"

# ---- the AppDir copy and the probe ------------------------------------------
copy_appdir() {
    rm -rf /tmp/copy
    mkdir -p /tmp/copy
    (cd /tmp/copy && "/appimage/$APPIMAGE_FILE" --appimage-extract >/dev/null) || exit 3
    APPDIR=/tmp/copy/squashfs-root
    cp /appimage/probes/desktopprobe "$APPDIR/shared/bin/desktopprobe"
    ln -f "$APPDIR/sharun" "$APPDIR/bin/desktopprobe"
    if [ -e "$APPDIR/lib/sharun-preload/glycin-fix.so" ]; then
        fail "glycin-fix.so is in the AppImage; it turns the glycin sandbox off"
    fi
    export XDG_RUNTIME_DIR=/tmp/run
    mkdir -p "$XDG_RUNTIME_DIR"
    chmod 700 "$XDG_RUNTIME_DIR"
}
probe() { (cd /tmp && APPDIR=$APPDIR "$APPDIR/AppRun" desktopprobe "$@" 2>&1); }

# pictures sandboxed|plain
pictures() {
    local out want ok yes no warn
    out="$(PROBE_LOADERS=1 probe pictures /appimage/probes/fixtures/*)"
    want="$(find /appimage/probes/fixtures -type f | wc -l)"
    ok="$(grep -c '^OK ' <<<"$out")"
    yes="$(grep -c 'sandboxed=yes' <<<"$out")"
    no="$(grep -c 'sandboxed=no' <<<"$out")"
    warn="$(grep -c 'Glycin running without sandbox' <<<"$out")"
    grep -E '^(OK|FAIL|LOADER)' <<<"$out" | sed 's|/appimage/probes/fixtures/||' | sed 's/^/    /'
    if [ "$ok" -ne "$want" ]; then
        fail "pictures ($1): $ok of $want decoded"
        grep -E '^FAIL' <<<"$out" | head -5
    elif [ "$1" = sandboxed ]; then
        if [ "$yes" -eq 4 ] && [ "$no" -eq 0 ] && [ "$warn" -eq 0 ]; then
            pass "pictures: $ok formats decode, the 4 loaders run in a sandbox (own user and pid namespace, seccomp filter, no_new_privs)"
        else
            fail "pictures: expected 4 loaders in a sandbox; got $yes in a sandbox, $no outside, $warn no-sandbox warnings"
        fi
    else
        if [ "$yes" -eq 0 ] && [ "$no" -eq 4 ] && [ "$warn" -gt 0 ]; then
            pass "pictures: $ok formats decode with no sandbox ($2), and glycin said so"
        else
            fail "pictures: expected 4 loaders outside a sandbox with a warning ($2); got $yes in a sandbox, $no outside, $warn warnings"
        fi
    fi
}

if [ "$SMOKE_PART" = blocked ]; then
    setup bubblewrap
    if bwrap --unshare-all --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/lib64 /lib64 \
        --symlink usr/bin /bin -- /bin/true 2>/dev/null; then
        fail "the container does not block the user namespace, thus this test shows nothing"
        exit 1
    fi
    echo "bubblewrap is installed and its namespaces are blocked"
    copy_appdir
    pictures plain "bubblewrap cannot make a namespace"
    exit "$status"
fi

# ---- 1. start ----------------------------------------------------------------
setup xvfb xauth dbus gnome-keyring
log=/tmp/breve.log
: > "$log"
# The keyring needs a password to create its first collection without a prompt.
setsid dbus-run-session -- bash -c '
    printf "breve-smoke" | gnome-keyring-daemon --unlock --daemonize --components=secrets >/dev/null
    RUST_LOG=info exec xvfb-run -a "$@"
' bash "/appimage/$APPIMAGE_FILE" --appimage-extract-and-run > "$log" 2>&1 &
pid=$!
seen=no
for _ in $(seq 1 "$SMOKE_WAIT"); do
    if grep -q 'no saved session' "$log"; then seen=yes; break; fi
    kill -0 "$pid" 2>/dev/null || break
    sleep 1
done
# A crash can follow the line; the app runs on for a few seconds.
sleep 5
alive=no
status_of_app=
if kill -0 "$pid" 2>/dev/null; then
    alive=yes
    kill -- -"$pid" 2>/dev/null
else
    wait "$pid"
    status_of_app=$?
fi
bad="$(grep -E "error while loading shared libraries|GLIBC_[A-Za-z0-9_.]+' not found|cannot open shared object|symbol lookup error|Segmentation fault|core dumped|Trace/breakpoint|Illegal instruction|Aborted|panicked at" "$log" | head -5)"
if [ -n "$bad" ]; then
    fail "start: the log shows a loader error or a crash:"
    echo "$bad"
elif [ "$seen" != yes ]; then
    fail "start: the log has no \"no saved session\" line after $SMOKE_WAIT seconds (status of the app: ${status_of_app:-still running})"
elif [ "$alive" != yes ]; then
    fail "start: the app ended by itself with status $status_of_app (139 is a segmentation fault)"
else
    pass "start: the log holds \"no saved session\", and the app ran on"
fi
if [ "$status" -ne 0 ]; then
    echo "---- the last lines of the log"
    tail -25 "$log"
fi
sleep 1

# ---- 2. pictures -------------------------------------------------------------
copy_appdir
# Linux Mint ships bubblewrap; the no-bubblewrap case applies only where the image has none.
if command -v bwrap >/dev/null; then
    echo "the image ships bubblewrap, thus the case of no bubblewrap is skipped"
else
    pictures plain "the machine has no bubblewrap"
    setup bubblewrap
fi
pictures sandboxed

# ---- 3. desktop features -----------------------------------------------------
setup hunspell-en-us fontconfig fonts-dejavu-core fonts-noto-color-emoji \
    sound-theme-freedesktop dconf-service
out="$(probe spell en_US)"
if grep -q '^RESULT spellcheck works' <<<"$out"; then
    pass "spell check: $(grep -E '^(PROVIDER|CORRECTIONS)' <<<"$out" | tr '\n' ' ')"
else
    fail "spell check does not work:"
    sed 's/^/    /' <<<"$out" | head -12
fi
out="$(probe fonts)"
if grep -q '^RESULT color emoji found' <<<"$out"; then
    pass "fonts: $(grep -E '^MATCH emoji' <<<"$out")"
else
    fail "no color emoji font:"
    sed 's/^/    /' <<<"$out" | head -12
fi
out="$(probe sound /usr/share/sounds/freedesktop/stereo/message-new-instant.oga)"
if grep -q '^RESULT sound works' <<<"$out"; then
    pass "sound: the cue plays through playbin3, and the recorder chain (Opus in Ogg) reaches EOS"
else
    fail "sound does not work:"
    sed 's/^/    /' <<<"$out" | head -16
fi
out="$(dbus-run-session -- bash -c "
    cd /tmp
    APPDIR=$APPDIR $APPDIR/AppRun desktopprobe settings set 4321 >/dev/null 2>&1
    sleep 1
    APPDIR=$APPDIR $APPDIR/AppRun desktopprobe settings get 2>&1
")"
if grep -q '^BACKEND DConfSettingsBackend' <<<"$out" && grep -q '^GET 4321' <<<"$out"; then
    pass "settings: a value that one process wrote through dconf is there in the next process"
else
    fail "settings do not persist:"
    sed 's/^/    /' <<<"$out" | head -8
fi
# The environment of an application that Breve starts from a desktop entry.
cat > /tmp/envdump.desktop <<DESKTOP
[Desktop Entry]
Type=Application
Name=envdump
Exec=sh -c 'env | sort > /tmp/launched-env.txt; pwd >> /tmp/launched-env.txt' sh %u
DESKTOP
rm -f /tmp/launched-env.txt
out="$(probe launch /tmp/envdump.desktop file:///tmp/x.txt)"
if [ ! -s /tmp/launched-env.txt ]; then
    fail "launch: the application did not start: $out"
elif grep -F "$APPDIR" /tmp/launched-env.txt; then
    fail "launch: the environment of the started application names the AppDir (lines above)"
else
    pass "launch: the application starts with no trace of the AppDir in its environment or its folder"
fi
exit "$status"
INSIDE

failed=0
for image in "${IMAGES[@]}"; do
    for part in main blocked; do
        echo "• $image ($part)"
        out="$(mktemp)"
        code=0
        extra=(--security-opt seccomp=unconfined)
        [[ "$part" == blocked ]] && extra=(--security-opt "seccomp=$PROFILE")
        "${podman[@]}" run --rm --security-opt label=disable "${extra[@]}" \
            --volume "$host_dir:/appimage:ro" \
            --env "APPIMAGE_FILE=$(basename "$APPIMAGE")" --env "SMOKE_WAIT=${SMOKE_WAIT:-90}" \
            --env "SMOKE_PART=$part" \
            "$image" bash -c "$INSIDE" > "$out" 2>&1 || code=$?
        sed 's/^/    /' "$out"
        rm -f "$out"
        case "$code" in
            0) echo "PASS $image ($part)" ;;
            3) echo "FAIL $image ($part): the container could not be set up"; failed=1 ;;
            *) echo "FAIL $image ($part)"; failed=1 ;;
        esac
    done
done
exit "$failed"
