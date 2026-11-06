#!/usr/bin/env bash
# Isolated normal server for real-browser acceptance. No production test mode.
set -euo pipefail
if (( $# != 0 )); then printf 'Usage: %s\n' "$0" >&2; exit 64; fi
script_dir=$(cd -- "$(dirname -- "$0")" && pwd -P)
project_root=$(cd -- "$script_dir/.." && pwd -P)
exec "$script_dir/dev-env.sh" bash -s -- "$project_root" <<'FIXTURE'
set -euo pipefail
umask 077
project_root=$1
cd -- "$project_root"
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
export PERSONAL_HUB_BIND=127.0.0.1:3307
binary="$project_root/target/debug/personal-hub"
printf '%s' 'browser-test-password-2026' | "$binary" owner init browser --password-stdin
printf 'Browser fixture: %s\nOpen http://127.0.0.1:3307/calendar\nMock account: browser\nMock password: browser-test-password-2026\n' "$fixture_dir"
binary_identity=$(stat -Lc '%d:%i' "$binary")
"$binary" &
server_pid=$!
wait "$server_pid"
server_pid=
FIXTURE
