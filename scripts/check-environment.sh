#!/usr/bin/env bash
# Check the toolchain with a disposable project, cache, and build directory.
set -euo pipefail

if (( $# != 0 )); then
    printf 'Usage: %s\n' "$0" >&2
    exit 64
fi

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
project_root=$(cd -- "$script_dir/.." && pwd -P)

exec "$script_dir/dev-env.sh" /bin/bash -s -- "$project_root" <<'CHECK'
set -euo pipefail
project_root=$1

printf 'Environment check: %s\n' "$(date -Is)"
for tool in rustup rustc cargo cc pkg-config nc git curl node npm; do
    printf '%s=' "$tool"
    command -v "$tool"
done
rustup show active-toolchain
rustup component list --installed
rustc -Vv
node --version
npm --version
cargo --version
cargo fmt --version
cargo clippy --version
cc --version | sed -n '1p'
pkg-config --version

write_probe=$(mktemp "$project_root/.environment-write-check.XXXXXXXX")
rm -- "$write_probe"
printf 'project-directory-write=passed\n'

curl --fail --silent --show-error --location --head \
    --connect-timeout 5 --max-time 30 --output /dev/null \
    --write-out 'rust-download http=%{http_code} connect=%{http_connect} tls=%{ssl_verify_result}\n' \
    https://static.rust-lang.org/dist/channel-rust-stable.toml
curl --fail --silent --show-error --location --head \
    --connect-timeout 5 --max-time 30 --output /dev/null \
    --write-out 'crates-index http=%{http_code} connect=%{http_connect} tls=%{ssl_verify_result}\n' \
    https://index.crates.io/config.json

smoke_dir=$(mktemp -d /tmp/personal-hub-envcheck.XXXXXXXX)
cleanup() {
    if [[ "$smoke_dir" == /tmp/personal-hub-envcheck.* && -d "$smoke_dir" && ! -L "$smoke_dir" ]]; then
        rm -rf -- "$smoke_dir"
    fi
}
trap cleanup EXIT
export CARGO_HOME="$smoke_dir/cargo-home"
export CARGO_TARGET_DIR="$smoke_dir/target"
mkdir "$smoke_dir/src"
cd -- "$smoke_dir"

cat > Cargo.toml <<'TOML'
[package]
name = "personal-hub-environment-smoke"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
itoa = "1"
TOML

cat > src/main.rs <<'RUST'
fn main() {
    let mut buffer = itoa::Buffer::new();
    println!("{}", buffer.format(42));
}

#[cfg(test)]
mod tests {
    #[test]
    fn dependency_formats_a_signed_integer() {
        let mut buffer = itoa::Buffer::new();
        assert_eq!(buffer.format(-42), "-42");
    }
}
RUST

printf '\n[dependency-download]\n'
cargo generate-lockfile
cargo fetch --locked
cargo tree --locked --offline
printf '\n[format]\n'
cargo fmt --check
printf '\n[build]\n'
cargo build --locked --offline
printf '\n[test]\n'
cargo test --locked --offline
printf '\n[clippy]\n'
cargo clippy --all-targets --locked --offline -- -D warnings
printf '\n[run]\n'
actual_output=$(cargo run --quiet --locked --offline)
if [[ "$actual_output" != 42 ]]; then
    printf 'Unexpected program output: %s\n' "$actual_output" >&2
    exit 1
fi
printf 'program-output=%s\n' "$actual_output"
printf 'environment-check=passed; temporary project/cache/build artifacts removed on exit\n'
CHECK

