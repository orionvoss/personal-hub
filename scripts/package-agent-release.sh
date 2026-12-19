#!/usr/bin/env bash
# Package standalone personal-hub-agent Linux x86_64 release tarball.
set -euo pipefail
umask 077
source_root=$(cd -- "$(dirname -- "$(readlink -f -- "$0")")/.." && pwd -P)
executable= output= version=
die() { printf 'package-agent-release: %s\n' "$*" >&2; exit 1; }
while (($#)); do
    (($# >= 2)) || die 'usage: package-agent-release.sh --binary ABS --output NEW_TAR_GZ --version LABEL'
    case $1 in
        --binary) executable=$2 ;;
        --output) output=$2 ;;
        --version) version=$2 ;;
        *) die "unknown option: $1" ;;
    esac
    shift 2
done
[[ $executable == /* && -f $executable && -x $executable ]] || die 'executable absolute --binary required'
[[ $output == /* && ! -e $output && ! -L $output && -d $(dirname -- "$output") ]] || die '--output must be a new absolute path in an existing directory'
[[ $version =~ ^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$ ]] || die 'invalid version label'

stage=$(mktemp -d "${TMPDIR:-/tmp}/phub-agent-pkg.XXXXXXXX")
trap '[[ -d $stage && ! -L $stage ]] && rm -rf -- "$stage"' EXIT

name=personal-hub-agent-$version
pkg=$stage/$name
install -d -m 700 "$pkg/bin" "$pkg/scripts" "$pkg/deploy/agent"
install -m 755 "$executable" "$pkg/bin/personal-hub-agent"
for s in install-agent.sh upgrade-agent.sh uninstall-agent.sh; do
    install -m 755 "$source_root/scripts/$s" "$pkg/scripts/$s"
done
install -m 644 "$source_root/deploy/agent/personal-hub-agent.service" "$pkg/deploy/agent/personal-hub-agent.service"
printf '%s\n' "$version" >"$pkg/VERSION"
revision=unknown
if command -v git >/dev/null && git -C "$source_root" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    revision=$(git -C "$source_root" rev-parse HEAD)
    [[ -z $(git -C "$source_root" status --porcelain) ]] || revision=$revision-dirty
fi
printf 'Source: https://github.com/orionvoss/personal-hub\nComponent: personal-hub-agent\nRevision: %s\nTarget: Debian 13 Linux x86_64 (systemd)\n' "$revision" >"$pkg/SOURCE.txt"
(cd -- "$pkg" && find . -type f ! -name SHA256SUMS -print0 | LC_ALL=C sort -z | xargs -0 sha256sum) >"$pkg/SHA256SUMS"

tmp=$(mktemp "$(dirname -- "$output")/.phub-agent-release.XXXXXX")
tar -C "$stage" -czf "$tmp" "$name"
ln -- "$tmp" "$output" || die 'output path appeared; refusing overwrite'
rm -- "$tmp"
printf 'Agent release package created: %s\n' "$output"
