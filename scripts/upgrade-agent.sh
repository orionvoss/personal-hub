#!/usr/bin/env bash
# Upgrade personal-hub-agent independently while preserving config & offline spool.
set -euo pipefail
umask 077

die() { printf 'upgrade-agent: %s\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null || die "missing command: $1"; }

mode=systemd
prefix=
binary_override=
from_github=false
release_tag=

while (($#)); do
    case $1 in
        --systemd) mode=systemd; shift ;;
        --prefix) mode=prefix; prefix=${2:-}; shift 2 ;;
        --binary) from_github=false; binary_override=${2:-}; shift 2 ;;
        --from-github) from_github=true; shift ;;
        --version) release_tag=${2:-}; shift 2 ;;
        *) die "unknown option: $1" ;;
    esac
done

need sha256sum
need install
need mktemp

work=
cleanup() {
    [[ -n $work && -d $work && ! -L $work ]] && rm -rf -- "$work"
    return 0
}
trap cleanup EXIT

pkg=$(cd -- "$(dirname -- "$(readlink -f -- "$0")")/.." && pwd -P)
new_bin=$binary_override
if [[ $from_github == true ]]; then
    need curl
    need tar
    base=https://github.com/orionvoss/personal-hub/releases
    route=latest/download
    if [[ -n $release_tag ]]; then
        [[ $release_tag =~ ^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$ ]] || die 'invalid release tag'
        route=download/$release_tag
    fi
    work=$(mktemp -d "${TMPDIR:-/tmp}/phub-agent-up.XXXXXXXX")
    manifest=$(curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
        --max-redirs 5 --connect-timeout 10 --max-time 30 "$base/$route/personal-hub-agent-linux-x86_64.sha256") \
        || die 'failed to fetch agent checksum from GitHub release'
    [[ $manifest =~ ^([0-9a-f]{64})\ \ personal-hub-agent-([A-Za-z0-9][A-Za-z0-9._-]{0,63})\.tar\.gz$ ]] \
        || die 'invalid agent checksum manifest format'
    expected=${BASH_REMATCH[1]}
    label=${BASH_REMATCH[2]}
    [[ -z $release_tag || $label == "$release_tag" ]] || die 'release tag mismatch'
    archive=personal-hub-agent-$label.tar.gz
    curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
        --max-redirs 5 --connect-timeout 10 --max-time 300 --output "$work/$archive" "$base/download/$label/$archive" \
        || die 'failed to download agent archive'
    actual=$(sha256sum -- "$work/$archive"); actual=${actual%% *}
    [[ $actual == "$expected" ]] || die 'agent archive checksum mismatch'
    mkdir -m 700 "$work/unpacked"
    tar -xzf "$work/$archive" --no-same-owner --no-same-permissions -C "$work/unpacked"
    pkg="$work/unpacked/personal-hub-agent-$label"
    (cd -- "$pkg" && sha256sum --check SHA256SUMS >/dev/null) || die 'agent internal SHA256SUMS mismatch'
    [[ -x $pkg/scripts/upgrade-agent.sh && -f $pkg/deploy/agent/personal-hub-agent.service ]] || die 'agent package incomplete'
    new_bin=$pkg/bin/personal-hub-agent
fi

[[ -n $new_bin && -f $new_bin && -x $new_bin ]] || die 'provide --binary PATH or --from-github'
"$new_bin" version >/dev/null || die 'new agent binary failed version self-check'

update_files() {
    local dest=$1
    local updater=$dest/libexec/personal-hub-agent/upgrade-agent.sh
    local unit=$dest/systemd/system/personal-hub-agent.service
    local wrapper=$dest/sbin/update-personal-hub-agent
    if [[ -z $dest ]]; then
        updater=/usr/local/libexec/personal-hub-agent/upgrade-agent.sh
        unit=/etc/systemd/system/personal-hub-agent.service
        wrapper=/usr/local/sbin/update-personal-hub-agent
    fi
    [[ -f $pkg/scripts/upgrade-agent.sh && -f $pkg/deploy/agent/personal-hub-agent.service ]] || return 0
    install -D -m 755 "$pkg/scripts/upgrade-agent.sh" "$updater.new.$$"
    install -D -m 644 "$pkg/deploy/agent/personal-hub-agent.service" "$unit.new.$$"
    if [[ -z $dest ]]; then
        install -D -m 755 /dev/stdin "$wrapper.new.$$" <<'EOF'
#!/bin/sh
exec /usr/local/libexec/personal-hub-agent/upgrade-agent.sh --from-github --systemd "$@"
EOF
    else
        install -D -m 755 /dev/stdin "$wrapper.new.$$" <<'EOF'
#!/bin/sh
prefix=$(cd -- "$(dirname -- "$0")/.." && pwd -P) || exit 1
exec "$prefix/libexec/personal-hub-agent/upgrade-agent.sh" --from-github --prefix "$prefix" "$@"
EOF
    fi
    mv -f -- "$unit.new.$$" "$unit"
    mv -f -- "$updater.new.$$" "$updater"
    mv -f -- "$wrapper.new.$$" "$wrapper"
}
if [[ $mode == prefix ]]; then
    [[ $prefix == /* && -d $prefix/bin ]] || die 'invalid --prefix'
    tmp_bin=$prefix/bin/.personal-hub-agent.new.$$
    install -m 755 "$new_bin" "$tmp_bin"
    mv -f -- "$tmp_bin" "$prefix/bin/personal-hub-agent"
    update_files "$prefix"
    printf 'Upgraded personal-hub-agent in %s (config and spool preserved)\n' "$prefix"
    exit 0
fi

(( EUID == 0 )) || die '--systemd mode requires root'
target=/usr/local/bin/personal-hub-agent
backup=/usr/local/bin/.personal-hub-agent.prev.$$
unit=/etc/systemd/system/personal-hub-agent.service
[[ ! -f $unit ]] || cp -p -- "$unit" "$unit.prev.$$"
was_active=false
if systemctl is-active --quiet personal-hub-agent.service; then
    was_active=true
    systemctl stop personal-hub-agent.service
fi
[[ ! -f $target ]] || cp -p -- "$target" "$backup"
install -m 755 "$new_bin" "$target.new.$$"
mv -f -- "$target.new.$$" "$target"
update_files ""
systemctl daemon-reload
if [[ $was_active == true ]]; then
    if ! systemctl start personal-hub-agent.service || ! systemctl is-active --quiet personal-hub-agent.service; then
        if [[ -f $backup ]]; then
            mv -f -- "$backup" "$target"
            if [[ -f $unit.prev.$$ ]]; then
                mv -f -- "$unit.prev.$$" "$unit"
                systemctl daemon-reload
            fi
            systemctl start personal-hub-agent.service || true
        fi
        die 'new agent failed to start; restored previous binary'
    fi
fi
rm -f -- "$backup" "$unit.prev.$$"
printf 'Upgraded personal-hub-agent successfully (config and spool preserved).\n'
