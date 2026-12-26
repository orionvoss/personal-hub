#!/usr/bin/env bash
# Isolated UI acceptance with a normal server and a local Graph/Gmail peer.
# No external service, production data, Python, Node or persistent helper service.
set -euo pipefail
if (( $# != 0 )); then printf 'Usage: %s\n' "$0" >&2; exit 64; fi
script_dir=$(cd -- "$(dirname -- "$0")" && pwd -P)
project_root=$(cd -- "$script_dir/.." && pwd -P)
if [[ ! -f "$project_root/frontend/dist/index.html" || ! -d "$project_root/frontend/dist/assets/app" ]]; then
    "$project_root/scripts/build-frontend.sh"
fi
exec "$script_dir/dev-env.sh" bash -s -- "$project_root" <<'FIXTURE'
set -euo pipefail
umask 077
cd -- "$1"
port=${PHUB_UI_PORT:-3391}
if ! [[ "$port" =~ ^[1-9][0-9]{0,4}$ ]] || (( port > 65535 )); then
    printf 'Invalid PHUB_UI_PORT.\n' >&2; exit 64
fi
if [[ -n "$(ss -H -ltn "sport = :$port")" ]]; then
    printf 'UI fixture port already in use: %s\n' "$port" >&2; exit 1
fi
fixture_control=$(mktemp -d /tmp/personal-hub-ui-browser.XXXXXXXX)
fixture_pid=
cleanup() {
    # The owning Rust fixture observes this file and drops its own server, peer
    # and private TempDirs. Never search for or stop unrelated Hub processes.
    touch -- "$fixture_control/stop"
    if [[ -n "$fixture_pid" ]]; then
        wait "$fixture_pid" || true
    fi
    if [[ "$fixture_control" =~ ^/tmp/personal-hub-ui-browser\.[A-Za-z0-9]{8}$ && -d "$fixture_control" && ! -L "$fixture_control" && "$(realpath -- "$fixture_control")" == "$fixture_control" ]]; then
        rm -f -- "$fixture_control/stop"
        rmdir -- "$fixture_control"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
export PHUB_UI_PORT="$port" PHUB_UI_STOP_FILE="$fixture_control/stop"
unset PERSONAL_HUB_PUBLIC_ORIGIN
printf 'UI fixture stop file: %s\n' "$PHUB_UI_STOP_FILE"
cargo test --locked --test device_sync mail_workspace_browser_fixture -- --ignored --nocapture &
fixture_pid=$!
wait "$fixture_pid"
fixture_pid=
FIXTURE
