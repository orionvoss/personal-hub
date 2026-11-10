#!/usr/bin/env bash
set -euo pipefail
umask 077
source_root=$(cd -- "$(dirname -- "$(readlink -f -- "$0")")/.." && pwd -P)
source "$source_root/deploy/common.sh"
executable= output= version=
while (($#)); do
    (($# >= 2)) || phub_die 'usage: package-release.sh --binary ABS --output NEW_TAR_GZ --version LABEL';
    case $1 in --binary) executable=$2;; --output) output=$2;; --version) version=$2;; *) phub_die 'unknown package option';; esac
    shift 2
done
phub_absolute "$executable"; phub_absolute "$output"
[[ -f $executable && -x $executable ]] || phub_die 'binary missing';
[[ $version =~ ^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$ ]] || phub_die 'invalid release label';
[[ ! -e $output && ! -L $output && -d $(dirname -- "$output") ]] || phub_die 'output must be new and its parent must exist';
stage=$(mktemp -d "${TMPDIR:-/tmp}/personal-hub-package.XXXXXXXX")
cleanup() { [[ -d $stage && ! -L $stage && $(realpath -- "$stage") == "$stage" ]] && rm -rf -- "$stage"; }
trap cleanup EXIT
name=personal-hub-$version
mkdir -m 700 "$stage/$name"
phub_payload "$source_root" "$stage/$name" "$executable"
printf '%s\n' "$version" >"$stage/$name/VERSION"
revision=unknown
if command -v git >/dev/null && git -C "$source_root" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    revision=$(git -C "$source_root" rev-parse HEAD)
    [[ -z $(git -C "$source_root" status --porcelain) ]] || revision=$revision-dirty
fi
printf 'Source: https://github.com/orionvoss/personal-hub\nRevision: %s\nBuild on the target Linux architecture: cargo build --release --locked\nRuntime requires the matching OpenSSL libraries and CA certificates.\n' "$revision" >"$stage/$name/SOURCE.txt"
(cd "$stage/$name"; find . -type f ! -name SHA256SUMS -print0 | LC_ALL=C sort -z | xargs -0 sha256sum >SHA256SUMS)
temporary=$(mktemp "$(dirname -- "$output")/.personal-hub-release.XXXXXX")
tar -C "$stage" -czf "$temporary" "$name"
ln -- "$temporary" "$output" || phub_die 'release output appeared; not overwritten';
rm -- "$temporary"
printf 'Release package created: %s\n' "$output"
