#!/usr/bin/env bash
# Build audited Mox v0.0.17 plus the recipient-response preservation fix.
# All inputs/cache/output stay under a NEW caller-selected absolute directory.
set -euo pipefail
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]] || {
  printf 'usage: %s /absolute/new/build-directory\n' "$0" >&2; exit 2;
}
case "$(uname -s)/$(uname -m)" in Linux/x86_64) ;; *) printf 'Pinned build is Linux x86_64.\n' >&2; exit 1;; esac
script_dir=$(cd -- "$(dirname -- "$0")" && pwd -P)
patch_file="$script_dir/../deploy/mail/mox-v0.0.17-recipient-response.patch"
build_dir=$1
umask 077
mkdir -- "$build_dir"
cd -- "$build_dir"
if [[ -n ${PERSONAL_HUB_MOX_GO_ARCHIVE:-} ]]; then
  cp -- "$PERSONAL_HUB_MOX_GO_ARCHIVE" go.tar.gz
else
  curl --fail --location --proto '=https' --tlsv1.2 --max-time 300 \
    https://go.dev/dl/go1.27.4.linux-amd64.tar.gz -o go.tar.gz
fi
printf '%s\n' '7226736c2339719cda28fbf3a54d71aa63bcefe376e98cef00034268dab24840  go.tar.gz' | sha256sum -c -
if [[ -n ${PERSONAL_HUB_MOX_SOURCE_ARCHIVE:-} ]]; then
  cp -- "$PERSONAL_HUB_MOX_SOURCE_ARCHIVE" source.tar.gz
else
  curl --fail --location --proto '=https' --tlsv1.2 --max-time 300 \
    https://codeload.github.com/mjl-/mox/tar.gz/refs/tags/v0.0.17 -o source.tar.gz
fi
printf '%s\n' '22f0d7deeaef6e8bae21f98e37ebcff7d18499591638b89eff484eb7fd06ea37  source.tar.gz' | sha256sum -c -
tar -xzf go.tar.gz
tar -xzf source.tar.gz
cd mox-0.0.17
# Stop repository discovery above this extracted source directory.
GIT_CEILING_DIRECTORIES="$build_dir" git apply --check "$patch_file"
GIT_CEILING_DIRECTORIES="$build_dir" git apply "$patch_file"
export GOTOOLCHAIN=local CGO_ENABLED=0 GOOS=linux GOARCH=amd64 GOAMD64=v1
export GOCACHE="$build_dir/cache" GOMODCACHE="$build_dir/modules" GOMAXPROCS=2
"$build_dir/go/bin/go" test -mod=vendor ./smtpclient ./queue
"$build_dir/go/bin/go" build -mod=vendor -trimpath -buildvcs=false -ldflags='-s -w -buildid=' -o "$build_dir/mox" .
cd -- "$build_dir"
{
  printf 'Mox source: v0.0.17; Personal Hub recipient-response patch: 1\n'
  printf 'Build: CGO_ENABLED=0 GOOS=linux GOARCH=amd64 GOAMD64=v1; -mod=vendor -trimpath -buildvcs=false -ldflags=-s,-w,-buildid=\n'
  "$build_dir/go/bin/go" version
  sha256sum source.tar.gz go.tar.gz "$patch_file" mox
} > BUILD-MANIFEST.txt
printf 'Built: %s/mox\nManifest: %s/BUILD-MANIFEST.txt\n' "$build_dir" "$build_dir"
