#!/usr/bin/env bash
# Bounded host smoke: actual empty server, normal backup/check/restore, same owned port.
set -euo pipefail
script_dir=$(cd -- "$(dirname -- "$0")" && pwd -P)
log_file=$(mktemp /tmp/personal-hub-android-recovery-smoke.XXXXXXXX)
fixture_pid=
control=
cleanup() {
    if [[ "$control" =~ ^/tmp/personal-hub-android-recovery\.[A-Za-z0-9]{8}$ && -d "$control" ]]; then touch -- "$control/stop"; fi
    if [[ -n "$fixture_pid" ]]; then wait "$fixture_pid" || true; fi
    if [[ "$log_file" =~ ^/tmp/personal-hub-android-recovery-smoke\.[A-Za-z0-9]{8}$ && -f "$log_file" && ! -L "$log_file" && "$(realpath -- "$log_file")" == "$log_file" ]]; then rm -f -- "$log_file"; fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
bash "$script_dir/android-recovery-fixture.sh" >"$log_file" 2>&1 &
fixture_pid=$!
for ((n=0;n<300;n++)); do
    if grep -q '^ANDROID_RECOVERY_READY=1' "$log_file"; then break; fi
    if ! kill -0 "$fixture_pid" 2>/dev/null; then printf 'Android restore smoke fixture failed before readiness.\n' >&2; exit 1; fi
    sleep 0.1
done
grep -q '^ANDROID_RECOVERY_READY=1' "$log_file"
control=$(sed -n 's/^ANDROID_RECOVERY_CONTROL=//p' "$log_file")
[[ "$control" =~ ^/tmp/personal-hub-android-recovery\.[A-Za-z0-9]{8}$ && -d "$control" ]]
touch -- "$control/restore"
for ((n=0;n<300;n++)); do
    if [[ -f "$control/restored.json" ]]; then break; fi
    if ! kill -0 "$fixture_pid" 2>/dev/null; then printf 'Android restore smoke fixture failed during recovery.\n' >&2; exit 1; fi
    sleep 0.1
done
[[ -f "$control/restored.json" ]]
grep -q '^ANDROID_RECOVERY_RESTORED=1' "$log_file"
printf 'android-recovery-fixture-smoke=passed; empty authority; real CLI create/check/restore; new generation; owned server restarted\n'
