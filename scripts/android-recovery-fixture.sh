#!/usr/bin/env bash
# Temporary real-server fixture for Android empty baselines and whole-database restore.
set -euo pipefail
if (( $# != 0 )); then printf 'Usage: %s\n' "$0" >&2; exit 64; fi
script_dir=$(cd -- "$(dirname -- "$0")" && pwd -P)
project_root=$(cd -- "$script_dir/.." && pwd -P)
exec "$script_dir/dev-env.sh" bash -s -- "$project_root" <<'FIXTURE'
set -euo pipefail
umask 077
cd -- "$1"
port=${PHUB_ANDROID_RECOVERY_PORT:-3392}
if ! [[ "$port" =~ ^[1-9][0-9]{0,4}$ ]] || (( port > 65535 )); then
    printf 'Invalid PHUB_ANDROID_RECOVERY_PORT.\n' >&2; exit 64
fi
if [[ -n "$(ss -H -ltn "sport = :$port")" ]]; then
    printf 'Android recovery fixture port is already occupied: %s\n' "$port" >&2; exit 1
fi
fixture_control=$(mktemp -d /tmp/personal-hub-android-recovery.XXXXXXXX)
fixture_pid=
cleanup() {
    touch -- "$fixture_control/stop"
    if [[ -n "$fixture_pid" ]]; then wait "$fixture_pid" || true; fi
    if [[ "$fixture_control" =~ ^/tmp/personal-hub-android-recovery\.[A-Za-z0-9]{8}$ && -d "$fixture_control" && ! -L "$fixture_control" && "$(realpath -- "$fixture_control")" == "$fixture_control" ]]; then
        rm -f -- "$fixture_control/stop" "$fixture_control/restore" "$fixture_control/restored.json" "$fixture_control/restored.tmp"
        rmdir -- "$fixture_control"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
export PHUB_ANDROID_RECOVERY_PORT="$port" PHUB_ANDROID_STOP_FILE="$fixture_control/stop"
unset PERSONAL_HUB_PUBLIC_ORIGIN
printf 'Android recovery fixture control: %s\n' "$fixture_control"
cargo test --locked --test android_recovery_fixture android_empty_restore_fixture -- --ignored --nocapture &
fixture_pid=$!
wait "$fixture_pid"
fixture_pid=
FIXTURE
