#!/usr/bin/env bash
# Live part of the pp-protocol contract test (X-03): check that the route fixture matches the web
# checkout, then decode every desktop GET route and the SSE stream of a seeded throwaway Pi Pocket
# server into the pp-protocol types.
#
# Usage:
#   scripts/contract/live.sh                    start a seeded throwaway server, run the live tests, stop it
#   scripts/contract/live.sh --data-dir DIR     use a server that already runs (for example a harness
#                                               instance: /mnt/games/tmp/ppd-harness/<id>/data)
#   scripts/contract/live.sh --serve            start the server and keep it up (Ctrl+C stops it)
#   scripts/contract/live.sh -- <args>          pass more arguments to the test binary
#
# Environment:
#   PPD_SEED_SERVER   the harness seed script (default: /mnt/games/Development/ppd-polish-hq/harness/seed-server.ts)
#   PI_POCKET_WEB     the Pi Pocket checkout the server runs from (default: /mnt/games/Development/pi-pocket)
#   PP_CONTRACT_TMP   where instance folders go (default: /mnt/games/tmp/ppd-contract)
#   CARGO_TARGET_DIR  as usual
#
# Safety: the server binds 127.0.0.2 on a free port, with HOME, PI_POCKET_DIR, and
# PI_CODING_AGENT_DIR inside its own instance folder (see seed-server.ts). The test refuses a data
# folder that is the real ~/.pi-pocket. No token is printed.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
SEED="${PPD_SEED_SERVER:-/mnt/games/Development/ppd-polish-hq/harness/seed-server.ts}"
WEB="${PI_POCKET_WEB:-/mnt/games/Development/pi-pocket}"
TMP_ROOT="${PP_CONTRACT_TMP:-/mnt/games/tmp/ppd-contract}"

data_dir=""
serve=0
extra=()
while [[ $# -gt 0 ]]; do
    case "$1" in
        --data-dir) data_dir="$2"; shift 2 ;;
        --serve) serve=1; shift ;;
        --) shift; extra=("$@"); break ;;
        -h|--help) sed -n '2,20p' "$0"; exit 0 ;;
        *) echo "Unknown argument: $1" >&2; exit 2 ;;
    esac
done

server_pid=""
instance=""
cleanup() {
    if [[ -n "$server_pid" ]] && kill -0 "$server_pid" 2>/dev/null; then
        kill "$server_pid" 2>/dev/null || true
        for _ in $(seq 1 50); do
            kill -0 "$server_pid" 2>/dev/null || break
            sleep 0.1
        done
        kill -9 "$server_pid" 2>/dev/null || true
    fi
    if [[ -n "$instance" ]]; then
        rm -rf "$instance"
    fi
}
trap cleanup EXIT INT TERM

if [[ -z "$data_dir" ]]; then
    if [[ ! -f "$SEED" ]]; then
        echo "Seed script not found: $SEED (set PPD_SEED_SERVER)" >&2
        exit 2
    fi
    instance="$TMP_ROOT/contract-$$"
    rm -rf "$instance"
    mkdir -p "$instance"
    ready="$instance/ready.json"
    node "$SEED" \
        --instance-dir "$instance" \
        --pi-pocket-repo "$WEB" \
        --host 127.0.0.2 \
        --port 0 \
        --seed full \
        --ready-file "$ready" \
        >"$instance/server.log" 2>&1 &
    server_pid=$!
    for _ in $(seq 1 1200); do
        [[ -f "$ready" ]] && break
        if ! kill -0 "$server_pid" 2>/dev/null; then
            echo "The seed server stopped. Log:" >&2
            cat "$instance/server.log" >&2
            exit 1
        fi
        sleep 0.1
    done
    if [[ ! -f "$ready" ]]; then
        echo "Timed out waiting for the seed server. Log:" >&2
        cat "$instance/server.log" >&2
        exit 1
    fi
    data_dir="$instance/data"
    echo "Seed server ready (data folder $data_dir)."
fi

if [[ "$serve" -eq 1 ]]; then
    echo "PP_CONTRACT_DATA_DIR=$data_dir"
    if [[ -n "$server_pid" ]]; then
        wait "$server_pid"
    fi
    exit 0
fi

cd "$REPO"
# The route fixture must match the checkout the server runs from.
node "$HERE/extract-routes.mjs" --web "$WEB" --check
PP_CONTRACT_DATA_DIR="$data_dir" cargo test -p pp-protocol \
    --test contract --test live_server -- --ignored --nocapture "${extra[@]}"
