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
# Runtime and required acceptance do not depend on Python or Node. Rust's
# resource regression checks the shipped native module graph; core UI behavior
# is accepted in a real browser, including offline/crypto/conflict boundaries.
for file in deploy/common.sh scripts/install.sh scripts/personal-hubctl scripts/update-personal-hub scripts/package-release.sh scripts/check-install.sh \
    scripts/package-agent-release.sh scripts/install-agent.sh scripts/upgrade-agent.sh scripts/uninstall-agent.sh \
    scripts/mail-download-mox.sh scripts/mail-hosted-fixture.sh \
    scripts/mail-hosted-hub-fixture.sh scripts/mail-resource-check.sh; do
    bash -n "$file"
done
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --locked --target-dir "$1/target"
cargo test --workspace --locked
printf 'server-check=passed; workspace checks and process/resource regressions included; private fixtures cleaned on drop\n'
CHECK
