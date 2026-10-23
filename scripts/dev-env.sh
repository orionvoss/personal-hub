#!/usr/bin/env bash
# Supply the existing WSL development defaults to this command's process only.
set -euo pipefail

if (( $# == 0 )); then
    printf 'Usage: %s <command> [arguments...]\n' "$0" >&2
    exit 64
fi

# An explicitly empty variable also counts as a caller-provided setting.
if [[ ! -v http_proxy ]]; then
    if [[ -v HTTP_PROXY ]]; then
        http_proxy=$HTTP_PROXY
    else
        http_proxy=http://172.21.48.1:7890
    fi
fi
if [[ ! -v https_proxy ]]; then
    if [[ -v HTTPS_PROXY ]]; then
        https_proxy=$HTTPS_PROXY
    else
        https_proxy=$http_proxy
    fi
fi
if [[ ! -v ALL_PROXY ]]; then
    if [[ -v all_proxy ]]; then
        ALL_PROXY=$all_proxy
    else
        ALL_PROXY=$http_proxy
    fi
fi
export http_proxy https_proxy ALL_PROXY

for dev_bin in "$HOME/.cargo/bin" "$HOME/.local/bin"; do
    case ":$PATH:" in
        *":$dev_bin:"*) ;;
        *) PATH="$dev_bin:$PATH" ;;
    esac
done
export PATH

exec "$@"

