#!/usr/bin/env bash
# Single full acceptance entry: quality gates, tests and the normal server build.
# tests/device_sync/core/{startup,assets}.rs owns process/configuration/resource regressions.
set -euo pipefail
if (( $# != 0 )); then printf 'Usage: %s\n' "$0" >&2; exit 64; fi
script_dir=$(cd -- "$(dirname -- "$0")" && pwd -P)
project_root=$(cd -- "$script_dir/.." && pwd -P)
exec "$script_dir/dev-env.sh" /bin/bash -s -- "$project_root" <<'CHECK'
set -euo pipefail
cd -- "$1"
for tool in curl timeout script; do
    command -v "$tool" >/dev/null || { printf 'Missing acceptance tool: %s\n' "$tool" >&2; exit 1; }
done
printf 'Acceptance UTC: %s\n' "$(date -u +%FT%TZ)"
web_node=${PHUB_NODE:-node}
command -v "$web_node" >/dev/null || { printf 'Missing Node.js for browser checks; install Node or set PHUB_NODE.\n' >&2; exit 1; }
web_check="$1/scripts/check-web.mjs"
# WSL may reuse a pre-existing Windows Node executable without installing another toolchain.
if [[ "$web_node" == *.exe ]] && command -v wslpath >/dev/null; then web_check=$(wslpath -w "$web_check"); fi
"$web_node" --experimental-vm-modules "$web_check"
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --locked --target-dir "$1/target"
printf 'server-check=passed; process/resource regressions included in cargo test; private fixtures cleaned on drop\n'
CHECK
