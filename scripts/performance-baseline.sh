#!/usr/bin/env bash
# All data, processes and any helper runtime are private temporary fixtures.
set -euo pipefail
script_dir=$(cd -- "$(dirname -- "$0")" && pwd -P)
project_root=$(cd -- "$script_dir/.." && pwd -P)
if [[ ! -f "$project_root/frontend/dist/index.html" || ! -d "$project_root/frontend/dist/assets/app" ]]; then
    "$project_root/scripts/build-frontend.sh"
fi
cd -- "$project_root"
"$script_dir/dev-env.sh" cargo build --release --locked
if command -v python3 >/dev/null 2>&1; then
    exec "$script_dir/dev-env.sh" python3 "$script_dir/performance-baseline.py" "$@"
fi
# Reuse the template's uv without changing system Python, PATH or user settings.
command -v uv >/dev/null 2>&1 || { printf 'Python 3 or uv is required for this optional baseline.\n' >&2; exit 1; }
umask 077
runtime_dir=$(mktemp -d /tmp/personal-hub-performance-runtime.XXXXXXXX)
cleanup() {
    if [[ "$runtime_dir" == /tmp/personal-hub-performance-runtime.* && -d "$runtime_dir" && ! -L "$runtime_dir" ]]; then
        rm -rf -- "$runtime_dir"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
export UV_PYTHON_INSTALL_DIR="$runtime_dir/python"
export UV_CACHE_DIR="$runtime_dir/cache"
"$script_dir/dev-env.sh" uv python install 3.13 --no-bin
python_path=$("$script_dir/dev-env.sh" uv python find --no-python-downloads 3.13)
"$script_dir/dev-env.sh" "$python_path" "$script_dir/performance-baseline.py" "$@"
