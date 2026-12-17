#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Build, test or run Breve in a local FreeBSD VM (QEMU with KVM).
#
# Usage: vm.sh <test|build|run|dist|smoke|ssh|stop|clean> [major]   major: 15 (default) or 14
#   test   sync the tree, build, run the tests (build.sh); the VM stops after
#   build  the same, without the tests
#   run    build, then open Breve in an X session in a QEMU window
#   dist   build a release and pack it: _dist/<version>-<commit>/breve-<version>-freebsd<major>-amd64.pkg
#   smoke  install that package in a fresh VM and check that its libraries resolve
#   ssh    a shell in the VM (boots it headless when it is off)
#   stop   shut the VM down
#   clean  delete the cache of that release: image, disk, key
#
# The disk is a qcow2 overlay that persists: packages, ~/.cargo and target/ stay,
# so a second run builds only what changed. Cache: $XDG_CACHE_HOME/breve-freebsd.
# A disk whose first boot was cut short can hang after "Loading configured
# modules" in serial.log; delete disk.qcow2 there and the next boot makes a new one.
# BREVE_BSD_MEM (MiB, 6144), BREVE_BSD_CPUS, BREVE_BSD_PORT (2200 + the major),
# BREVE_BSD_DISK (60G), BREVE_BSD_VERSION (for example 15.1), BREVE_BSD_KEEP=1
# (keep the VM up after test, build or dist) and BREVE_BSD_FORCE=1 (boot with less
# free memory than the VM plus 2 GiB) override the defaults.
set -euo pipefail

cmd="${1:-test}"
major="${2:-15}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
mirror=https://download.freebsd.org/releases/VM-IMAGES
# root holds the image and the key; cache holds one VM (smoke has its own).
root="${XDG_CACHE_HOME:-$HOME/.cache}/breve-freebsd/$major"
cache="$root"
mem="${BREVE_BSD_MEM:-6144}"
half=$(( $(nproc) / 2 ))
cpus="${BREVE_BSD_CPUS:-$(( half < 1 ? 1 : half > 8 ? 8 : half ))}"
remote=/root/breve
ssh_setup() {
    ssh_opts=(-o StrictHostKeyChecking=no -o "UserKnownHostsFile=$cache/known_hosts"
        -o LogLevel=ERROR -o ConnectTimeout=5 -i "$root/id_ed25519" -p "$port")
}

die() { echo "freebsd-vm: $*" >&2; exit 1; }
vm() { ssh "${ssh_opts[@]}" root@127.0.0.1 "$@"; }
# A pid file that outlived its QEMU (an OOM kill, a power loss) can name a reused pid.
running() {
    [[ -f "$cache/pid" ]] || return 1
    local pid
    pid="$(cat "$cache/pid")"
    kill -0 "$pid" 2>/dev/null && grep -qa "breve-freebsd-$major" "/proc/$pid/cmdline" 2>/dev/null
}

[[ "$major" =~ ^[0-9]+$ ]] || die "the release is a major number, such as 15 or 14"
# One port per release; a 14 and a 15 VM can run side by side. 10# reads 015 as decimal.
port="${BREVE_BSD_PORT:-$(( 2200 + 10#$major ))}"
ssh_setup

# The newest X.Y-RELEASE of the major on the mirror, kept after the first download.
version() {
    if [[ -n "${BREVE_BSD_VERSION:-}" ]]; then echo "$BREVE_BSD_VERSION"; return; fi
    if [[ -f "$root/version" ]]; then cat "$root/version"; return; fi
    curl -fsSL "$mirror/" | grep -o "href=\"$major\.[0-9]*-RELEASE/\"" \
        | grep -o "$major\.[0-9]*" | sort -t. -k2 -n | tail -1 || true
}

fetch_image() {
    [[ -f "$root/base.qcow2" ]] && return
    local ver name url sum
    ver="$(version)"
    [[ -n "$ver" ]] || die "no $major.x release on $mirror"
    name="FreeBSD-$ver-RELEASE-amd64-BASIC-CLOUDINIT-ufs.qcow2.xz"
    url="$mirror/$ver-RELEASE/amd64/Latest"
    mkdir -p "$root"
    echo "freebsd-vm: downloading $name"
    curl -fL --progress-bar -o "$root/$name" "$url/$name"
    sum="$(curl -fsSL "$url/CHECKSUM.SHA256" | awk -v n="($name)" '$2 == n {print $4}')"
    [[ -n "$sum" ]] || die "no checksum for $name"
    echo "$sum  $root/$name" | sha256sum -c --quiet || die "checksum mismatch for $name"
    # -f: a decompress cut short leaves the output behind.
    xz -d -f -T0 "$root/$name"
    mv "$root/${name%.xz}" "$root/base.qcow2"
    echo "$ver" > "$root/version"
}

make_disk() {
    [[ -f "$cache/disk.qcow2" ]] && return
    bash "$repo/build-aux/disk-guard.sh"
    mkdir -p "$cache"
    rm -f "$cache/known_hosts"
    [[ -f "$root/id_ed25519" ]] || ssh-keygen -q -t ed25519 -N '' -C breve-freebsd-vm -f "$root/id_ed25519"
    local seed="$cache/seed"
    mkdir -p "$seed"
    printf 'instance-id: breve-%s\nlocal-hostname: breve-freebsd\n' "$major" > "$seed/meta-data"
    sed "s|@KEY@|$(cat "$root/id_ed25519.pub")|" "$here/user-data.in" > "$seed/user-data"
    genisoimage -quiet -output "$cache/seed.iso" -volid cidata -joliet -rock \
        "$seed/user-data" "$seed/meta-data"
    # The disk marks the setup as done; it comes last.
    qemu-img create -q -f qcow2 -b "$root/base.qcow2" -F qcow2 "$cache/disk.qcow2" "${BREVE_BSD_DISK:-60G}"
}

# $1: headless or window. A VM up in the other mode stops first.
boot() {
    local mode="$1"
    if running; then
        [[ "$(cat "$cache/mode")" == "$mode" ]] && return
        stop_vm
    fi
    fetch_image
    make_disk
    local avail
    avail="$(awk '/^MemAvailable:/ {print int($2 / 1024)}' /proc/meminfo)"
    # The kernel OOM killer picks QEMU first when the host runs short of memory.
    (( avail > mem + 2048 )) || [[ "${BREVE_BSD_FORCE:-0}" == 1 ]] \
        || die "$avail MiB free for a $mem MiB VM plus 2048 MiB for the host; set BREVE_BSD_MEM lower, or BREVE_BSD_FORCE=1"
    local args=(-name "breve-freebsd-$major" -machine q35,accel=kvm -cpu host -m "$mem" -smp "$cpus"
        -drive "file=$cache/disk.qcow2,if=virtio,discard=unmap"
        -drive "file=$cache/seed.iso,media=cdrom,readonly=on"
        -nic "user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:$port-:22"
        -pidfile "$cache/pid" -serial "file:$cache/serial.log")
    if [[ "$mode" == window ]]; then
        args+=(-vga std -usb -device usb-tablet)
        # A QEMU without qemu-ui-gtk still serves VNC.
        if qemu-system-x86_64 -display help 2>/dev/null | grep -qx gtk; then
            args+=(-display gtk)
        else
            # VNC display N listens on 5900 + N; per release like the SSH port, never negative.
            local vnc=$(( port >= 2200 ? port - 2200 : port % 100 ))
            args+=(-display none -vnc "127.0.0.1:$vnc")
            echo "freebsd-vm: no GTK display in QEMU; open vnc://127.0.0.1:$((5900 + vnc))"
        fi
    else
        args+=(-display none -vga none)
    fi
    echo "$mode" > "$cache/mode"
    rm -f "$cache/pid"
    # 9>&-: QEMU outlives this run and must not hold its lock.
    nohup nice -n 10 qemu-system-x86_64 "${args[@]}" > "$cache/qemu.log" 2>&1 9>&- &
    echo "freebsd-vm: booting FreeBSD $(cat "$root/version") ($mode, $mem MiB, $cpus CPUs)"
    local t
    for t in $(seq 1 120); do
        vm true 2>/dev/null && return
        kill -0 $! 2>/dev/null || die "QEMU exited; see $cache/qemu.log"
        sleep 3
    done
    stop_vm
    die "no SSH after 6 minutes, so the VM is stopped; see $cache/qemu.log. A first boot that hangs needs: rm $cache/disk.qcow2"
}

stop_vm() {
    running || return 0
    vm 'shutdown -p now' >/dev/null 2>&1 || true
    local t
    for t in $(seq 1 60); do running || break; sleep 1; done
    running && kill "$(cat "$cache/pid")"
    rm -f "$cache/pid"
}

# $1: a package list file. Installs it once for each change to the list.
packages() {
    local list mark
    list="$(grep -v '^#' "$1" | tr '\n' ' ')"
    mark="/var/db/breve-pkg-$(basename "$1" .txt)-$(echo "$list" | sha256sum | cut -c1-12)"
    vm "test -f $mark" && return
    echo "freebsd-vm: pkg install from $(basename "$1")"
    vm "env ASSUME_ALWAYS_YES=yes pkg bootstrap -f >/dev/null && pkg install -y rsync $list && touch $mark"
}

# The files git sees on the host, tracked plus untracked and not ignored, that exist (a deletion not
# yet staged is gone). No .git is copied; a worktree syncs too. A file from the last sync that
# the host no longer has is removed in the VM too; target/ and _build/ stay.
sync_tree() {
    local list="$cache/files" rsh="ssh ${ssh_opts[*]}" stale
    (cd "$repo" && git -c core.quotePath=false ls-files -co --exclude-standard \
        | while IFS= read -r f; do if [[ -e "$f" || -L "$f" ]]; then printf '%s\n' "$f"; fi; done) \
        | LC_ALL=C sort > "$list"
    vm "mkdir -p $remote"
    # Stale first: a folder that became a file blocks rsync until it is gone.
    stale="$(vm "cat $remote/.breve-synced 2>/dev/null || true" | LC_ALL=C comm -23 - "$list")"
    if [[ -n "$stale" ]]; then
        printf '%s\n' "$stale" | tr '\n' '\0' | vm "cd $remote && xargs -0 rm -rf --"
    fi
    rsync -a --files-from="$list" -e "$rsh" "$repo/" "root@127.0.0.1:$remote/"
    vm "cat > $remote/.breve-synced" < "$list"
}

# A swap file of BREVE_BSD_SWAP MiB (8192), created once: the release build with thin LTO peaks
# above the 4 to 6 GiB that the VM gets.
swap() {
    # The mark comes last; an interrupted dd creates the file again. swapon fails where the image's
    # own swap is already on, so swapinfo decides.
    vm "test -f /usr/swap0.done" && return
    # A swap file from before the mark is in use: keep it.
    vm "swapinfo | grep -q md99 && touch /usr/swap0.done" && return
    echo "freebsd-vm: making a swap file"
    vm "rm -f /usr/swap0 && dd if=/dev/zero of=/usr/swap0 bs=1m count=${BREVE_BSD_SWAP:-8192} status=none &&
        chmod 600 /usr/swap0 &&
        { grep -q /usr/swap0 /etc/fstab || echo 'md99 none swap sw,file=/usr/swap0,late 0 0' >> /etc/fstab; } &&
        { swapon -aL; swapinfo | grep -q md99; } && touch /usr/swap0.done"
}

build() {
    swap
    packages "$here/packages.txt"
    sync_tree
    vm "cd $remote && CARGO_INCREMENTAL=0 bash build-aux/freebsd/build.sh $*"
}

# Starts X on vt9 with twm, a session bus, an unlocked keyring and `just run`.
start_x() {
    vm "cat > /root/.breve-session" <<EOF
export LANG=C.UTF-8
cd $remote
eval "\$(printf '' | gnome-keyring-daemon --unlock --components=secrets)"
export GNOME_KEYRING_CONTROL SSH_AUTH_SOCK
twm &
xterm -geometry 100x20+0+0 &
just run > /root/breve-run.log 2>&1
EOF
    vm "pkill -x Xorg; daemon -o /root/xinit.log xinit /usr/local/bin/dbus-run-session sh /root/.breve-session -- :0 vt9"
    echo "freebsd-vm: Breve opens in the QEMU window; its log is /root/breve-run.log in the VM"
}

# The KLIPY and the GIPHY key, one per line, from the environment or from .klipy and .giphy, as
# build.rs reads them. An empty line means no key.
gif_keys() {
    local pair var file key
    for pair in KLIPY_API_KEY:.klipy GIPHY_API_KEY:.giphy; do
        var="${pair%%:*}" file="$repo/${pair#*:}"
        key="${!var:-}"
        [[ -z "$key" && -f "$file" ]] && key="$(tr -d '[:space:]' < "$file")"
        printf '%s\n' "$key"
    done
}

app_version() {
    sed -n "s/^  version: '\(.*\)',$/\1/p" "$repo/meson.build" | head -n 1
}

# pkg's own lowercase name; `pkg info breve` and the `breve` command match the file.
package_name() {
    echo "breve-$(app_version)-freebsd$major-amd64.pkg"
}

# The folder of `just dist`: _dist/<version>-<commit>, with -dirty for a modified tree.
dist_dir() {
    local version commit
    version="$(app_version)"
    commit="$(git -C "$repo" rev-parse --short=8 HEAD)"
    [[ -z "$(git -C "$repo" status --porcelain)" ]] || commit="$commit-dirty"
    echo "$repo/_dist/$version-$commit"
}

# The package goes into _dist only after its sum matches the VM copy and the key check passes. The
# folder is named before the build, from the synced tree.
dist() {
    local bake="${BREVE_BAKE_GIF_KEYS:-0}" out file sum
    out="$(dist_dir)"
    file="$out/$(package_name)"
    # Globals: the EXIT trap runs after dist returns.
    # The copy waits outside _dist; a failed dist leaves no folder there for the sweep to count.
    part="$(mktemp)" unpacked="$(mktemp -d)"
    trap 'rm -rf "$unpacked" "$part"; stop_after' EXIT
    swap
    packages "$here/packages.txt"
    packages "$here/packages-runtime.txt"
    sync_tree
    if [[ "$bake" == 1 ]]; then gif_keys; fi \
        | vm "cd $remote && BREVE_BAKE_GIF_KEYS=$bake bash build-aux/freebsd/pkg.sh"
    vm "cat $remote/_pkg/breve-*.pkg" > "$part"
    sum="$(vm "sha256 -q $remote/_pkg/breve-*.pkg")"
    [[ "$(sha256sum "$part" | cut -d' ' -f1)" == "$sum" ]] || die "the copy of the package does not match the VM"
    tar -xf "$part" -C "$unpacked" usr/local/bin/breve 2>/dev/null \
        || tar -xf "$part" -C "$unpacked" /usr/local/bin/breve
    bash "$repo/build-aux/gif-keys-check.sh" "$unpacked/usr/local/bin/breve"
    mkdir -p "$out"
    mv "$part" "$file"
    (cd "$out" && sha256sum "$(basename "$file")" > "$(basename "$file").sha256")
    echo "freebsd-vm: $file"
}

# A fresh VM on the same image installs the package from dist. It has its own disk, seed and port,
# and is deleted afterwards.
smoke() {
    local file
    file="$(dist_dir)/$(package_name)"
    [[ -f "$file" ]] || die "no $file; run dist first"
    cache="$root/smoke" port=$((port + 100))
    ssh_setup
    stop_vm
    rm -rf "$cache"
    trap 'stop_vm; rm -rf "$cache"' EXIT
    boot headless
    vm "cat > /tmp/breve.pkg" < "$file"
    vm 'set -e; env ASSUME_ALWAYS_YES=yes pkg bootstrap -f >/dev/null
        pkg install -y /tmp/breve.pkg
        libs="$(ldd /usr/local/bin/breve)"
        if printf "%s\n" "$libs" | grep "not found"; then exit 1; fi
        test -f /usr/local/share/breve/breve.gresource
        keys="$(gsettings list-keys io.github.ceearrbee.Breve)"
        test -n "$keys"
        echo "freebsd-vm: the package installs, its libraries resolve, its schema is compiled"'
}

# The VM stops on any exit of test, build and dist, unless BREVE_BSD_KEEP=1. A function called as `f
# || x` runs without errexit; none is set.
stop_after() { [[ "${BREVE_BSD_KEEP:-0}" == 1 ]] || stop_vm; }

# One of these at a time per release: each stops a VM running in the other mode, and the exit trap
# of test, build and dist stops a VM that another run is using.
case "$cmd" in
    test | build | run | dist | smoke | clean)
        mkdir -p "$root"
        exec 9> "$root/lock"
        flock -n 9 || die "another vm.sh runs for FreeBSD $major; wait for it"
        ;;
esac

case "$cmd" in
    test | build)
        trap stop_after EXIT
        boot headless
        if [[ "$cmd" == build ]]; then build --build-only; else build; fi
        ;;
    run)
        boot window
        packages "$here/packages-gui.txt"
        build --build-only
        start_x
        ;;
    dist)
        trap stop_after EXIT
        boot headless
        dist
        ;;
    smoke) smoke ;;
    ssh)
        running || boot headless
        exec ssh "${ssh_opts[@]}" -t root@127.0.0.1 "cd $remote 2>/dev/null; exec \$SHELL -l"
        ;;
    stop) stop_vm ;;
    clean)
        stop_vm
        # Keep the lock file this run holds; a run that starts now still waits.
        find "$root" -mindepth 1 -maxdepth 1 ! -name lock -exec rm -rf {} +
        echo "freebsd-vm: removed $root"
        ;;
    *) die "unknown command '$cmd'; see the head of $0" ;;
esac
