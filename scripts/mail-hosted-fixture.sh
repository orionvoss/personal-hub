#!/usr/bin/env bash
# Isolated *normal* Mox server. No DNS/MX changes, external delivery or localserve
# bypasses. The test configuration binds only literal loopback addresses.
set -euo pipefail
project=$(cd -- "$(dirname -- "$(readlink -f -- "$0")")/.." && pwd -P)
cd -- "$project"
[[ $(id -u) == 0 ]] || { printf 'The isolated chroot fixture requires root; it never changes host directory permissions.\n' >&2; exit 1; }
for tool in unshare chroot mount sha256sum; do command -v "$tool" >/dev/null; done
umask 077
mkdir -p target/mail-hosted
if [[ $# == 2 && $1 == --resume ]]; then
  runtime=$2
  [[ "$runtime" =~ ^/tmp/personal-hub-hosted\.[A-Za-z0-9]+$ && -d "$runtime" && ! -L "$runtime" && "$(realpath -- "$runtime")" == "$runtime" ]] || exit 2
  for entry in .personal-hub-mail-fixture mox mox.conf domains.conf; do
    [[ -f "$runtime/$entry" && ! -L "$runtime/$entry" ]] || exit 2
  done
  [[ -x "$runtime/mox" && -d "$runtime/proc" && ! -L "$runtime/proc" && "$(realpath -- "$runtime/proc")" == "$runtime/proc" ]] || exit 2
  [[ $(cat -- "$runtime/.personal-hub-mail-fixture") == personal-hub-mail-fixture-v1 ]] || exit 2
elif [[ $# == 0 ]]; then
  binary=${PERSONAL_HUB_TEST_MOX_BINARY:-$project/target/mail-hosted/patched-build/mox}
  [[ "$binary" == /* && -f "$binary" && -x "$binary" ]] || {
    printf 'Build the pinned patched Mox using scripts/mail-build-mox.sh first.\n' >&2; exit 1;
  }
  runtime=$(mktemp -d /tmp/personal-hub-hosted.XXXXXX)
  chmod 750 "$runtime"
  # Only generate synthetic certificates/accounts. Never run localserve itself.
  "$binary" localserve -dir "$runtime" -initonly >/dev/null 2>&1 || {
    printf 'Synthetic Mox initialization failed; retained private fixture: %s\n' "$runtime" >&2; exit 1;
  }
  sed -i 's/^LogLevel: traceauth/LogLevel: error/; s/^User: 0/User: 65534/' "$runtime/mox.conf"
  printf '\nNoFixPermissions: true\n' >> "$runtime/mox.conf"
  install -m 755 -- "$binary" "$runtime/mox"
  mkdir -p "$runtime/etc/ssl/certs" "$runtime/proc"
  printf 'nameserver 127.0.0.1\noptions timeout:1 attempts:1\n' > "$runtime/etc/resolv.conf"
  printf '127.0.0.1 smtp.sender-fixture.test localhost\n::1 localhost\n' > "$runtime/etc/hosts"
  if [[ -f /etc/ssl/certs/ca-certificates.crt ]]; then
    cp -- /etc/ssl/certs/ca-certificates.crt "$runtime/etc/ssl/certs/ca-certificates.crt"
  fi
  printf 'personal-hub-mail-fixture-v1\n' > "$runtime/.personal-hub-mail-fixture"
  # Newly created mktemp directory only; no existing user tree is changed.
  chown -R 65534:65534 -- "$runtime"
else
  printf 'usage: %s [--resume /tmp/personal-hub-hosted.FIXTURE]\n' "$0" >&2; exit 2
fi
printf '%s\n' "$runtime" > target/mail-hosted/runtime-path
sha256sum "$runtime/mox" > target/mail-hosted/runtime-binary.sha256
printf 'Mox fixture: %s\n' "$runtime"
# Mount visibility is private to these processes and disappears on exit. The
# host / permission, DNS, network namespace and service configuration stay intact.
exec unshare --mount --propagation private bash -c '
  set -euo pipefail
  runtime=$1
  mount -t proc -o nosuid,nodev,noexec proc "$runtime/proc"
  exec chroot "$runtime" /mox -config /mox.conf serve
' fixture "$runtime"
