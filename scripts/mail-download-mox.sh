#!/usr/bin/env bash
# Fetch the pinned upstream build into a new path without installing it.
set -euo pipefail
if [[ $# != 1 || "$1" != /* ]]; then
  printf 'usage: %s /absolute/new/output/mox\n' "$0" >&2
  exit 2
fi
target=$1
[[ ! -e "$target" && ! -L "$target" ]] || { printf 'target already exists\n' >&2; exit 1; }
case "$(uname -s)/$(uname -m)" in Linux/x86_64) ;; *) printf 'This pinned binary is Linux x86_64 only.\n' >&2; exit 1;; esac
parent=$(dirname -- "$target")
mkdir -p -- "$parent"
temporary=$(mktemp "$parent/.mox-download.XXXXXX")
trap 'rm -f -- "$temporary"' EXIT
curl --fail --location --proto '=https' --tlsv1.2 --connect-timeout 15 --max-time 300 \
  'https://beta.gobuilds.org/github.com/mjl-/mox@v0.0.17/linux-amd64-go1.27.4/dl' -o "$temporary"
printf 'b901f6602da40826b994d125b1b089938b1ed69d588050d9518a1959ff81b39a  %s\n' "$temporary" | sha256sum -c -
chmod 755 "$temporary"
# Hard-link creation fails if another process created target in the meantime.
ln -- "$temporary" "$target"
printf 'Verified upstream Mox v0.0.17-go1.27.4 at %s.\n' "$target"
