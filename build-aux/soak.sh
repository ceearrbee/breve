#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Sample a running Breve until it exits: memory, open files and log size, as tab-separated lines.
# Reads counts and sizes only, never the log text.
#
# Usage: soak.sh PID LOG_DIR [seconds between samples]
set -euo pipefail

pid=${1:?usage: soak.sh PID LOG_DIR [seconds]}
log_dir=${2:?usage: soak.sh PID LOG_DIR [seconds]}
every=${3:-60}

[ -r "/proc/$pid/status" ] || { echo "no process $pid" >&2; exit 1; }
[ -d "$log_dir" ] || { echo "no log folder $log_dir" >&2; exit 1; }

printf 'time\trss_kb\tswap_kb\topen_files\tlog_kb\n'
while memory=$(awk '/^VmRSS/ {rss = $2} /^VmSwap/ {swap = $2} END {if (rss == "") exit 1; print rss "\t" swap}' \
    "/proc/$pid/status" 2> /dev/null); do
    files=$(find "/proc/$pid/fd" -mindepth 1 -maxdepth 1 2> /dev/null | wc -l) || true
    log=$(du -sk "$log_dir" | cut -f1)
    printf '%s\t%s\t%s\t%s\n' "$(date +%FT%T)" "$memory" "$files" "$log"
    sleep "$every"
done
