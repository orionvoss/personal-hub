#!/usr/bin/env bash
# Browser Hub fixture against an already running private normal Mox.
# Mox/SMTP peers are owned separately; this stops only its own Hub fixture.
set -euo pipefail
if (( $# != 1 )); then printf 'Usage: %s /tmp/personal-hub-hosted.XXXXXX/mox.conf\n' "$0" >&2; exit 64; fi
script_dir=$(cd -- "$(dirname -- "$0")" && pwd -P)
project_root=$(cd -- "$script_dir/.." && pwd -P)
mox_config=$(realpath -- "$1")
if [[ ! "$mox_config" =~ ^/tmp/personal-hub-hosted\.[A-Za-z0-9]+/mox\.conf$ || ! -f "$mox_config" ]]; then
    printf 'Only an existing private Mox fixture configuration is accepted.\n' >&2; exit 64
fi
if [[ ! -f "$project_root/frontend/dist/index.html" || ! -d "$project_root/frontend/dist/assets/app" ]]; then
    "$project_root/scripts/build-frontend.sh"
fi
exec "$script_dir/dev-env.sh" bash -s -- "$project_root" "$mox_config" <<'FIXTURE'
set -euo pipefail
umask 077
cd -- "$1"
port=${PHUB_HOSTED_UI_PORT:-3393}
if ! [[ "$port" =~ ^[1-9][0-9]{0,4}$ ]] || (( port > 65535 )); then exit 64; fi
if [[ -n "$(ss -H -ltn "sport = :$port")" ]]; then
    printf 'Hosted UI fixture port already in use: %s\n' "$port" >&2; exit 1
fi
control=$(mktemp -d /tmp/personal-hub-hosted-ui.XXXXXXXX)
fixture_pid=
cleanup() {
    touch -- "$control/stop"
    if [[ -n "$fixture_pid" ]]; then wait "$fixture_pid" || true; fi
    if [[ "$control" =~ ^/tmp/personal-hub-hosted-ui\.[A-Za-z0-9]{8}$ && -d "$control" && ! -L "$control" && "$(realpath -- "$control")" == "$control" ]]; then
        rm -f -- "$control/stop"
        rmdir -- "$control"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
export PHUB_TEST_MOX=1 PHUB_TEST_MOX_CONFIG="$2" PHUB_HOSTED_UI_PORT="$port" PHUB_HOSTED_UI_STOP_FILE="$control/stop"
unset PERSONAL_HUB_PUBLIC_ORIGIN
printf 'Hosted UI fixture stop file: %s\n' "$PHUB_HOSTED_UI_STOP_FILE"
cargo test --locked --test device_sync mail_hosted_browser_fixture -- --ignored --nocapture &
fixture_pid=$!
wait "$fixture_pid"
fixture_pid=
FIXTURE
