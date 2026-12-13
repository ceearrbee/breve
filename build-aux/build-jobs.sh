#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Print how many parallel jobs a release build of this crate can use, given the memory that is free
# now.
#
# A release build uses the most memory of anything in this repository. Thin LTO optimizes the whole
# dependency graph in one rustc process, and that process reached 5.4G at four jobs and 11.1G at
# twenty-four here. Cargo gives the full jobserver to that last rustc; its thread count, and
# therefore its peak memory, follows the CPU count and not the free memory. On a desktop that also
# runs a browser, the kernel then kills rustc, and cargo reports only "(signal: 9, SIGKILL: kill)".
#
# Usage: build-jobs.sh [available_kb] [cpus]
# The two arguments are for the tests. Without them the script reads
# /proc/meminfo and nproc, or sysctl on FreeBSD.
set -euo pipefail

# The measured peak of that rustc: a constant part, plus what each added job adds. The two
# measurements above give 4.3G and 282M. Both numbers here include a margin; the estimate stays
# above the true peak.
BASE_MIB=4608
PER_JOB_MIB=384
# The memory that stays free for the rest of the machine. This is the only margin: the job count is
# set once, at the start, and a browser that grows during the next ten minutes can still push the
# build out of memory.
RESERVE_FLOOR_MIB=2048

available_kb="${1:-}"
if [[ -z "$available_kb" ]]; then
    if [[ -r /proc/meminfo ]]; then
        available_kb="$(awk '/^MemAvailable:/ {print $2}' /proc/meminfo 2>/dev/null || echo 0)"
    elif command -v vm_stat >/dev/null; then
        # macOS: free, inactive and speculative pages.
        available_kb="$(vm_stat | awk '/page size of/ {size = $8}
            /^Pages (free|inactive|speculative):/ {gsub(/\./, "", $NF); pages += $NF}
            END {print int(pages * size / 1024)}' || true)"
    else
        # FreeBSD: free plus inactive pages, the nearest to MemAvailable.
        available_kb="$(sysctl -n hw.pagesize vm.stats.vm.v_free_count vm.stats.vm.v_inactive_count 2>/dev/null \
            | awk 'NR == 1 {size = $1} NR > 1 {pages += $1} END {print int(pages * size / 1024)}' || true)"
    fi
fi
cpus="${2:-$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 1)}"

# A kernel without MemAvailable reports nothing useful; use the CPU count.
if [[ ! "$available_kb" =~ ^[0-9]+$ ]] || (( available_kb == 0 )); then
    echo "$cpus"
    exit 0
fi

available_mib=$(( available_kb / 1024 ))
# Keep a quarter of what is free, and never less than the floor.
reserve_mib=$(( available_mib / 4 ))
(( reserve_mib < RESERVE_FLOOR_MIB )) && reserve_mib=$RESERVE_FLOOR_MIB
budget_mib=$(( available_mib - reserve_mib - BASE_MIB ))

if (( budget_mib < PER_JOB_MIB )); then
    jobs=1
    cat >&2 <<MSG
warning: ${available_mib}M is free, and one rustc needs about $(( (BASE_MIB + 512) / 1024 ))G
         for a release build of this crate. The kernel can kill it: cargo then
         says "(signal: 9, SIGKILL: kill)". Close what you can, or build the
         development profile: meson setup -Dprofile=development
MSG
else
    jobs=$(( budget_mib / PER_JOB_MIB ))
fi

(( jobs > cpus )) && jobs=$cpus
echo "$jobs"
