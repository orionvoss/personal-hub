#!/usr/bin/env bash
# Isolated normal server for real-browser acceptance. No production test mode.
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
project_root=$1
cd -- "$project_root"
port=${PHUB_BROWSER_PORT:-3307}
if ! [[ "$port" =~ ^[1-9][0-9]{0,4}$ ]] || (( port > 65535 )); then
    printf 'Invalid PHUB_BROWSER_PORT.\n' >&2
    exit 64
fi
if [[ -n "$(ss -H -ltn "sport = :$port")" ]]; then
    printf 'Browser fixture port is already in use: %s\n' "$port" >&2
    exit 1
fi
cargo build --locked
fixture_dir=$(mktemp -d /tmp/personal-hub-calendar-browser.XXXXXXXX)
server_pid=
binary_identity=
cleanup() {
    if [[ -n "$server_pid" ]]; then
        if [[ "$(stat -Lc '%d:%i' "/proc/$server_pid/exe")" != "$binary_identity" ]] || ! grep -zFxq "PERSONAL_HUB_DB_PATH=$PERSONAL_HUB_DB_PATH" "/proc/$server_pid/environ"; then
            printf 'Fixture process identity mismatch; leaving process and files intact.\n' >&2
            return 1
        fi
        kill -INT "$server_pid" 2>/dev/null || true
        wait "$server_pid" 2>/dev/null || true
    fi
    if [[ "$fixture_dir" =~ ^/tmp/personal-hub-calendar-browser\.[A-Za-z0-9]{8}$ && -d "$fixture_dir" && ! -L "$fixture_dir" && "$(realpath -- "$fixture_dir")" == "$fixture_dir" ]]; then
        rm -rf -- "$fixture_dir"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
export PERSONAL_HUB_DB_PATH="$fixture_dir/calendar.sqlite3"
export PERSONAL_HUB_BIND="127.0.0.1:$port"
unset PERSONAL_HUB_PUBLIC_ORIGIN
binary="$project_root/target/debug/personal-hub"
export PHUB_FIXTURE_BINARY="$binary"
mock_key=$(script -qec 'exec "$PHUB_FIXTURE_BINARY" owner init' /dev/null </dev/null | tr -d '\r' | grep -Ex 'phubk2_[0-9a-f]{64}')
printf 'Browser fixture: %s\nOpen http://127.0.0.1:%s/calendar\nMock access key: %s\n' "$fixture_dir" "$port" "$mock_key"
"$binary" entry invite
unset mock_key PHUB_FIXTURE_BINARY
binary_identity=$(stat -Lc '%d:%i' "$binary")
"$binary" &
server_pid=$!
wait "$server_pid"
server_pid=
FIXTURE
