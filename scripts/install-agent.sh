#!/usr/bin/env bash
# Install personal-hub-agent from an extracted release package or verified GitHub Release.
# Supports both --systemd (recommended on Debian 13 VPS) and isolated --prefix (non-root tests).
set -euo pipefail
umask 077

die() { printf 'install-agent: %s\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null || die "missing command: $1"; }

source_dir=$(cd -- "$(dirname -- "$(readlink -f -- "$0")")/.." && pwd -P)
mode=systemd
prefix=
server=
server_id=
token_file=
token_stdin=false
release_tag=
binary_override=
from_github=false

while (($#)); do
    case $1 in
        --systemd) mode=systemd; shift ;;
        --prefix) mode=prefix; prefix=${2:-}; shift 2 ;;
        --server) server=${2:-}; shift 2 ;;
        --server-id) server_id=${2:-}; shift 2 ;;
        --token-stdin) token_stdin=true; shift ;;
        --token-file) token_file=${2:-}; shift 2 ;;
        --binary) binary_override=${2:-}; shift 2 ;;
        --from-github) from_github=true; shift ;;
        --version) release_tag=${2:-}; shift 2 ;;
        *) die "unknown option: $1" ;;
    esac
done

if [[ -n $server || -n $server_id || -n $token_file || $token_stdin == true ]]; then
    [[ -n $server && -n $server_id ]] || die 'server and server-id required'
    if [[ $token_stdin == true ]]; then
        [[ -z $token_file ]] || die 'choose one token source'
    else
        [[ -n $token_file ]] || die 'missing registration token'
    fi
fi
need sha256sum
need install
need mktemp

work=
cleanup() {
    [[ -n $work && -d $work && ! -L $work ]] && rm -rf -- "$work"
    return 0
}
trap cleanup EXIT

agent_bin=$binary_override
pkg=$source_dir

if [[ $from_github == true ]]; then
    need curl
    need tar
    [[ $(uname -s) == Linux && $(uname -m) == x86_64 ]] || die 'GitHub agent package targets Linux x86_64'
    base=https://github.com/orionvoss/personal-hub/releases
    route=latest/download
    if [[ -n $release_tag ]]; then
        [[ $release_tag =~ ^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$ ]] || die 'invalid release tag'
        route=download/$release_tag
    fi
    work=$(mktemp -d "${TMPDIR:-/tmp}/phub-agent-dl.XXXXXXXX")
    manifest=$(curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
        --max-redirs 5 --connect-timeout 10 --max-time 30 "$base/$route/personal-hub-agent-linux-x86_64.sha256") \
        || die 'failed to fetch agent checksum from GitHub release'
    [[ $manifest =~ ^([0-9a-f]{64})\ \ personal-hub-agent-([A-Za-z0-9][A-Za-z0-9._-]{0,63})\.tar\.gz$ ]] \
        || die 'invalid agent checksum manifest format'
    expected=${BASH_REMATCH[1]}
    label=${BASH_REMATCH[2]}
    [[ -z $release_tag || $release_tag == "$label" ]] || die 'release tag mismatch'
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
    agent_bin=$pkg/bin/personal-hub-agent
fi

if [[ -z $agent_bin ]]; then
    agent_bin=$source_dir/bin/personal-hub-agent
fi
[[ -f $agent_bin && -x $agent_bin ]] || die "agent binary missing or not executable: $agent_bin"

if [[ $mode == prefix ]]; then
    [[ $prefix == /* ]] || die '--prefix must be an absolute path'
    [[ ! -e $prefix/config/agent.json && ! -L $prefix/config/agent.json && ! -e $prefix/state/spool.json ]] || die 'existing registration or offline queue, refusing reinstall'
    install -d -m 700 "$prefix/bin" "$prefix/config" "$prefix/state"
    install -m 755 "$agent_bin" "$prefix/bin/personal-hub-agent"
    if [[ -n $server ]]; then
        source_args=(--token-stdin)
        if [[ $token_stdin == false ]]; then source_args=(--token-file "$token_file"); fi
        "$prefix/bin/personal-hub-agent" register --server "$server" --server-id "$server_id" \
            --config "$prefix/config/agent.json" --spool "$prefix/state/spool.json" "${source_args[@]}"
    fi
    printf 'Installed personal-hub-agent under %s\n' "$prefix"
    exit 0
fi

# Systemd deployment mode (Debian 13)
(( EUID == 0 )) || die '--systemd mode requires root'
for path in /etc/personal-hub-agent /var/lib/personal-hub-agent; do
    [[ ! -L $path ]] || die "refusing symlink directory: $path"
done
for path in /etc/personal-hub-agent/agent.json /var/lib/personal-hub-agent/spool.json; do
    [[ ! -e $path && ! -L $path ]] || die "已有配置或离线队列，拒绝重新绑定。请核对配置后用 systemctl enable --now personal-hub-agent.service 恢复，升级请用 update-personal-hub-agent"
done
if ! id -u personal-hub-agent >/dev/null 2>&1; then
    useradd --system --user-group --no-create-home --shell /usr/sbin/nologin personal-hub-agent
fi
[[ $(id -u personal-hub-agent) != 0 ]] || die 'refusing privileged agent user'
install -d -m 700 -o personal-hub-agent -g personal-hub-agent /etc/personal-hub-agent
install -d -m 700 -o personal-hub-agent -g personal-hub-agent /var/lib/personal-hub-agent
install -m 755 "$agent_bin" /usr/local/bin/personal-hub-agent
install -D -m 755 "$pkg/scripts/upgrade-agent.sh" /usr/local/libexec/personal-hub-agent/upgrade-agent.sh
install -D -m 755 /dev/stdin /usr/local/sbin/update-personal-hub-agent <<\EOF
#!/bin/sh
exec /usr/local/libexec/personal-hub-agent/upgrade-agent.sh --from-github --systemd "$@"
EOF
install -m 644 "$pkg/deploy/agent/personal-hub-agent.service" /etc/systemd/system/personal-hub-agent.service
systemctl daemon-reload

if [[ -n $server ]]; then
    if [[ $token_stdin == false ]]; then
        [[ -f $token_file && ! -L $token_file ]] || die 'invalid token file'
        tok_mode=$(stat -c %a -- "$token_file")
        (( (8#$tok_mode & 077) == 0 )) || die 'expected private token file'
        exec < "$token_file"
    fi
    runuser -u personal-hub-agent -- /usr/local/bin/personal-hub-agent register \
        --server "$server" --server-id "$server_id" \
        --config /etc/personal-hub-agent/agent.json \
        --spool /var/lib/personal-hub-agent/spool.json \
        --token-stdin || die '注册失败，请核对服务器、凭证有效期和网络，再重新生成命令'
    [[ -f /etc/personal-hub-agent/agent.json && ! -L /etc/personal-hub-agent/agent.json ]] \
        || die 'registration finished without creating /etc/personal-hub-agent/agent.json'
    cfg_owner=$(stat -c %U -- /etc/personal-hub-agent/agent.json)
    cfg_mode=$(stat -c %a -- /etc/personal-hub-agent/agent.json)
    [[ $cfg_owner == personal-hub-agent && $cfg_mode == 600 ]] \
        || die "unexpected agent config ownership or mode: ${cfg_owner} ${cfg_mode} (expected personal-hub-agent 600)"
fi

if [[ -f /etc/personal-hub-agent/agent.json ]]; then
    systemctl enable --now personal-hub-agent.service && systemctl is-enabled personal-hub-agent.service &&
        systemctl is-active personal-hub-agent.service ||
        die '注册已完成，启动未确认。请检查 systemctl status personal-hub-agent，再运行 systemctl enable --now personal-hub-agent。请勿重新注册。'
    printf 'personal-hub-agent installed and started via systemd.\n'
else
    printf 'personal-hub-agent binary and systemd unit installed. Run register with --token-stdin, then: systemctl enable --now personal-hub-agent.service\n'
fi
