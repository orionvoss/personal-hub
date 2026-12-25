#!/usr/bin/env bash
# All downloads and service management are isolated. The non-root fixture omits only the systemd root guard.
set -euo pipefail
export LC_ALL=C
export archive=$1 hub=$2 scenario=$3 root
root=$(dirname "$archive")
export prefix=$root/quick
if [[ $scenario == replay ]]; then prefix=$root/other; fi
curl() {
    local url=${!#}
    case "$url" in
        https://github.com/orionvoss/personal-hub/releases/latest/download/personal-hub-agent-linux-x86_64.sha256)
            pwd > "$root/work-path"
            if [[ $scenario == bad-internal ]]; then
                (cd "$root" && tar -xzf "$archive" && printf 'tampered' >>personal-hub-agent-test-v1/scripts/install-agent.sh &&
                    tar -czf broken.tar.gz personal-hub-agent-test-v1 && sha256sum broken.tar.gz | sed 's/broken.tar.gz/personal-hub-agent-test-v1.tar.gz/')
            else
                (cd "$root" && sha256sum personal-hub-agent-test-v1.tar.gz)
            fi ;;
        https://github.com/orionvoss/personal-hub/releases/download/test-v1/personal-hub-agent-test-v1.tar.gz)
            if [[ $scenario == bad-checksum ]]; then
                printf 'invalid' > personal-hub-agent-test-v1.tar.gz
            elif [[ $scenario == bad-internal ]]; then
                cp "$root/broken.tar.gz" personal-hub-agent-test-v1.tar.gz
            else
                cp "$archive" .
            fi ;;
        *) return 99 ;;
    esac
}
bash() {
    if [[ $# == 0 ]]; then command bash; return; fi
    [[ $* == 'scripts/install-agent.sh --systemd --server https://fixture.example.org --server-id quick --token-stdin' ]] || return 98
    local id=$6
    if [[ $scenario == wrong-server ]]; then id=edge-01; fi
    PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK=1 command bash "$1" --prefix "$prefix" \
        --server "http://$hub" --server-id "$id" --token-stdin
}
systemctl() { return 97; }
useradd() { return 97; }
export -f curl bash systemctl useradd
status=0
command bash > "$root/result" 2>&1 || status=$?
[[ ! -d $(<"$root/work-path") ]] || { echo 'download cleanup failed'; exit 96; }
case "$scenario" in
    first)
        [[ $status == 0 && $(stat -c %a "$prefix/config/agent.json") == 600 ]] || { echo 'first install failed'; exit 1; }
        printf 'keep' > "$prefix/state/spool.json"
        stat -c %i "$prefix/config/agent.json" > "$root/identity" ;;
    repeat)
        [[ $status != 0 && $(<"$prefix/state/spool.json") == keep && $(<"$root/identity") == "$(stat -c %i "$prefix/config/agent.json")" ]] || exit 96 ;;
    bad-internal) grep -q 'did NOT match' "$root/result" || exit 96 ;;
    bad-checksum) grep -q 'FAILED' "$root/result" || exit 96 ;;
    *) grep -q 'HTTP 401' "$root/result" || exit 96 ;;
esac
if [[ $scenario != first ]]; then [[ $status != 0 ]]; fi
