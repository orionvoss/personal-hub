#!/usr/bin/env bash
# Developer-only entry; installed production services do not require Cargo.
set -euo pipefail
(($# == 0)) || { printf 'Usage: scripts/check-install.sh (from a source checkout)\n' >&2; exit 64; }
project_root=$(cd -- "$(dirname -- "$(readlink -f -- "$0")")/.." && pwd -P)
[[ -f $project_root/Cargo.toml && -f $project_root/tests/device_sync/core/install.rs ]] || {
    printf 'Installation acceptance runs from the source checkout with Rust/Cargo.\n' >&2
    exit 1
}
if [[ ! -f "$project_root/frontend/dist/index.html" || ! -d "$project_root/frontend/dist/assets/app" ]]; then
    "$project_root/scripts/build-frontend.sh"
fi
cd -- "$project_root"
exec cargo test --locked --test device_sync core::install::installed_prefix_initialization_backup_restore_upgrade -- --exact
