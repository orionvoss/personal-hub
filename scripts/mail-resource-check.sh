#!/usr/bin/env bash
# Run INSIDE a transient systemd cgroup. Requires exclusive fixture ports.
# Never stops an existing process; all cleanup targets are children started here.
set -euo pipefail
[[ $# == 5 && $(id -u) == 0 ]] || {
  printf 'usage (root, bounded cgroup): %s /tmp/personal-hub-hosted.FIXTURE /absolute/release-test /absolute/caddy /absolute/python /absolute/new/report-directory\n' "$0" >&2; exit 2;
}
runtime=$1
test_binary=$2
caddy=$3
python=$4
output=$5
project=$(cd -- "$(dirname -- "$(readlink -f -- "$0")")/.." && pwd -P)
[[ "$runtime" == /tmp/personal-hub-hosted.* && "$(realpath "$runtime")" == "$runtime" && ! -L "$runtime" ]] || exit 2
[[ $(cat "$runtime/.personal-hub-mail-fixture") == personal-hub-mail-fixture-v1 ]] || exit 2
for executable in "$test_binary" "$caddy" "$python"; do [[ "$executable" == /* && -f "$executable" && -x "$executable" ]] || exit 2; done
[[ "$output" == /* && ! -e "$output" && ! -L "$output" ]] || exit 2
group=$(sed -n 's/^0:://p' /proc/self/cgroup)
[[ -n "$group" && "$group" != / ]]
cgroup=/sys/fs/cgroup$group
[[ $(cat "$cgroup/memory.max") != max && $(cat "$cgroup/memory.swap.max") == 0 ]] || {
  printf 'Use a transient cgroup with MemoryMax and MemorySwapMax=0.\n' >&2; exit 2;
}
umask 077
mkdir -- "$output"
cd -- "$project"
peer_pid=
mox_pid=
cleanup() {
  result=$?
  trap - EXIT
  for pid in "$mox_pid" "$peer_pid"; do
    if [[ -n "$pid" ]] && kill -0 "$pid" 2>/dev/null; then kill -TERM "$pid" 2>/dev/null || true; fi
  done
  for pid in "$mox_pid" "$peer_pid"; do
    if [[ -n "$pid" ]]; then wait "$pid" 2>/dev/null || true; fi
  done
  for name in memory.current memory.peak memory.events memory.swap.current memory.max memory.high memory.swap.max cpu.max cpuset.cpus.effective cpu.stat; do
    printf '%s\n' "$name" >> "$output/cgroup-final.txt"
    cat "$cgroup/$name" >> "$output/cgroup-final.txt"
  done
  printf 'exit_code=%s\n' "$result" >> "$output/cgroup-final.txt"
  exit "$result"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
"$python" "$project/scripts/mail-smtp-fixture.py" serve --state "$output/smtp-peer" > "$output/peer.log" 2>&1 &
peer_pid=$!
export GOMEMLIMIT=220MiB GOGC=75
"$project/scripts/mail-hosted-fixture.sh" --resume "$runtime" > "$output/mox.log" 2>&1 &
mox_pid=$!
ready=0
for _ in $(seq 1 100); do
  kill -0 "$peer_pid" 2>/dev/null && kill -0 "$mox_pid" 2>/dev/null || { printf 'Fixture startup failed; see private report logs.\n' >&2; exit 1; }
  if (echo >/dev/tcp/127.0.0.1/1143) 2>/dev/null && [[ -S "$runtime/ctl" ]]; then ready=1; break; fi
  sleep 0.1
done
[[ $ready == 1 ]] || exit 1
mox_child=$(pgrep -P "$mox_pid" -x mox)
[[ "$mox_child" =~ ^[0-9]+$ ]]
for pid in "$mox_pid" "$mox_child" "$peer_pid"; do
  [[ $(sed -n 's/^0:://p' "/proc/$pid/cgroup") == "$group" ]] || exit 1
done
sha256sum "$test_binary" "$project/target/release/personal-hub" "$runtime/mox" "$caddy" > "$output/binaries.sha256"
export PHUB_TEST_MOX=1 PHUB_TEST_MOX_CONFIG="$runtime/mox.conf" PHUB_TEST_MOX_PID="$mox_child"
export PHUB_TEST_SMTP_STATE="$output/smtp-peer" PHUB_TEST_CADDY="$caddy"
export PHUB_MAIL_RESOURCE_RUN=1 PHUB_MAIL_RESOURCE_REPORT="$output/resources.json"
"$test_binary" mail_hosted_combined_resource_load --ignored --test-threads=1 --nocapture > "$output/test.log" 2>&1
cat "$output/test.log"
