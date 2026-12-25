#!/usr/bin/env bash
# Build and CSP-verify the React/TypeScript frontend bundle into frontend/dist/.
set -euo pipefail

ci_mode=0
while (( $# > 0 )); do
    case "$1" in
        --ci) ci_mode=1 ;;
        *)
            printf 'Usage: %s [--ci]\n' "$0" >&2
            exit 64
            ;;
    esac
    shift
done

script_dir=$(cd -- "$(dirname -- "$0")" && pwd -P)
project_root=$(cd -- "$script_dir/.." && pwd -P)
frontend_dir="$project_root/frontend"

for tool in node npm; do
    command -v "$tool" >/dev/null || { printf 'Missing frontend build tool: %s\n' "$tool" >&2; exit 1; }
done

cd -- "$frontend_dir"
if (( ci_mode )) || [[ ! -d node_modules ]] || [[ ! -f node_modules/.package-lock.json ]] || [[ package-lock.json -nt node_modules/.package-lock.json ]]; then
    npm ci --no-audit --no-fund
fi
npm run check
