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
cleanup() {
    if [[ -n "$server_pid" ]]; then
        kill -INT "$server_pid" 2>/dev/null || true
        wait "$server_pid" 2>/dev/null || true
    fi
    if [[ "$fixture_dir" == /tmp/personal-hub-calendar-browser.* && -d "$fixture_dir" && ! -L "$fixture_dir" ]]; then
        rm -rf -- "$fixture_dir"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
export PERSONAL_HUB_DB_PATH="$fixture_dir/calendar.sqlite3"
export PERSONAL_HUB_BIND=127.0.0.1:3307
binary="$project_root/target/debug/personal-hub"
"$binary" device add browser-A "$fixture_dir/A.header"
"$binary" device add browser-B "$fixture_dir/B.header"
printf 'Browser fixture: %s\nOpen http://127.0.0.1:3307/calendar and select A.header or B.header from this private directory.\n' "$fixture_dir"
"$binary" &
server_pid=$!
wait "$server_pid"
server_pid=
FIXTURE
