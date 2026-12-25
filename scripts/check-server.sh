#!/usr/bin/env bash
# Single full acceptance entry: quality gates, tests and the normal server build.
# tests/device_sync/core/{startup,assets}.rs owns process/configuration/resource regressions.
set -euo pipefail
if (( $# != 0 )); then printf 'Usage: %s\n' "$0" >&2; exit 64; fi
script_dir=$(cd -- "$(dirname -- "$0")" && pwd -P)
project_root=$(cd -- "$script_dir/.." && pwd -P)
cd -- "$project_root"
for tool in curl timeout script; do
    command -v "$tool" >/dev/null || { printf 'Missing acceptance tool: %s\n' "$tool" >&2; exit 1; }
done
printf 'Acceptance UTC: %s\n' "$(date -u +%FT%TZ)"
# Runtime and required acceptance do not depend on Python or Node. Rust's
# resource regression checks the shipped native module graph; core UI behavior
# is accepted in a real browser, including offline/login/conflict boundaries.
for file in deploy/common.sh scripts/*.sh scripts/personal-hubctl scripts/update-personal-hub tests/device_sync/probe-install.sh; do
    if [[ $file == scripts/bootstrap-agent.sh ]]; then
        sed '1d;$d' "$file" | bash -n
    else
        bash -n "$file"
    fi
done
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$project_root/target}"
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --locked
export PHUB_TEST_AGENT_BIN="$CARGO_TARGET_DIR/debug/personal-hub-agent"
cargo test --workspace --locked
printf 'server-check=passed; workspace checks and process/resource regressions included; private fixtures cleaned on drop\n'
