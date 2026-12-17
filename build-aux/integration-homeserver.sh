#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# A Synapse container for the integration tests (src/matrix/integration_tests.rs). It allows open
# registration, uses high rate limits and listens on localhost:8008. `start` waits until it answers,
# and `stop` removes it and its data.
#
# Usage: build-aux/integration-homeserver.sh start|stop

set -euo pipefail

NAME=breve-test-synapse
IMAGE=docker.io/matrixdotorg/synapse:latest
DATA="${TMPDIR:-/tmp}/breve-test-synapse"
ENGINE="$(command -v podman || command -v docker || true)"
[[ -n "$ENGINE" ]] || { echo "error: no podman and no docker" >&2; exit 1; }

case "${1:-}" in
start)
    "$ENGINE" rm -f "$NAME" >/dev/null 2>&1 || true
    rm -rf "$DATA"
    mkdir -p "$DATA"
    "$ENGINE" run --rm -v "$DATA:/data:Z" \
        -e SYNAPSE_SERVER_NAME=localhost -e SYNAPSE_REPORT_STATS=no \
        "$IMAGE" generate >/dev/null
    # The generated file ends in a comment with no newline.
    echo >> "$DATA/homeserver.yaml"
    cat >> "$DATA/homeserver.yaml" <<'YAML'
enable_registration: true
enable_registration_without_verification: true
rc_message: {per_second: 1000, burst_count: 1000}
rc_registration: {per_second: 1000, burst_count: 1000}
rc_login: {address: {per_second: 1000, burst_count: 1000}, account: {per_second: 1000, burst_count: 1000}}
rc_joins: {local: {per_second: 1000, burst_count: 1000}, remote: {per_second: 1000, burst_count: 1000}}
rc_invites: {per_room: {per_second: 1000, burst_count: 1000}, per_user: {per_second: 1000, burst_count: 1000}}
YAML
    # The test server allows open registration: it listens on this computer only.
    "$ENGINE" run -d --name "$NAME" -p 127.0.0.1:8008:8008 -v "$DATA:/data:Z" "$IMAGE" >/dev/null
    for _ in $(seq 60); do
        if curl -fs http://localhost:8008/_matrix/client/versions >/dev/null; then
            echo "✓ Synapse answers on http://localhost:8008"
            exit 0
        fi
        sleep 1
    done
    echo "error: Synapse did not answer" >&2
    "$ENGINE" logs "$NAME" | tail -20 >&2
    "$ENGINE" rm -f "$NAME" >/dev/null 2>&1 || true
    exit 1
    ;;
stop)
    "$ENGINE" rm -f "$NAME" >/dev/null 2>&1 || true
    rm -rf "$DATA"
    ;;
*)
    echo "usage: $0 start|stop" >&2
    exit 2
    ;;
esac
