#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Report whether the disk has enough room to build this repository.
#
# A link needs room to grow its output file, and a full disk answers with SIGBUS: `ld terminated
# with signal 7 [Bus error], core dumped`. That looks like a compiler fault but isn't one; this
# guard states the true cause before the build starts. This repository's debug tree can pass 100G,
# and a link can die with 3.5G free.
#
# Usage: disk-guard.sh [available_kb]
# The argument is for the tests. Without it the script reads the filesystem
# that holds the repository.
set -euo pipefail

# Below this, a link can't be relied on to finish; the build stops.
HARD_FLOOR_GIB=5
# Below this, a build can finish, but a full build can still fill the disk.
WARN_FLOOR_GIB=25

available_kb="${1:-}"
if [[ -z "$available_kb" ]]; then
    here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
    # POSIX output, which GNU and BSD df both write.
    available_kb="$(df -Pk "$here" 2>/dev/null | awk 'NR == 2 {print $4}')"
fi

# A filesystem that gives no answer gives no information. Say so and continue.
if [[ ! "$available_kb" =~ ^[0-9]+$ ]]; then
    echo "warning: the free space could not be read, thus it is not checked" >&2
    exit 0
fi

available_gib=$(( available_kb / 1024 / 1024 ))

if (( available_gib < HARD_FLOOR_GIB )); then
    cat >&2 <<MSG
error: ${available_gib}G is free, and a link needs more than ${HARD_FLOOR_GIB}G.
       A link on a full disk fails with "ld terminated with signal 7 [Bus
       error]", which reads as a compiler fault and is not one.
       Free some room, or drop the build caches: rm -rf target/debug, or
       just prune.
MSG
    exit 1
fi

if (( available_gib < WARN_FLOOR_GIB )); then
    echo "warning: ${available_gib}G is free. A full build of this repository" \
        "can take tens of gigabytes, and a link fails with SIGBUS when the" \
        "disk fills." >&2
fi

exit 0
