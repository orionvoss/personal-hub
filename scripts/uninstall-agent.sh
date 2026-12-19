#!/usr/bin/env bash
# Uninstall personal-hub-agent systemd unit and binary; optionally --purge config and spool.
set -euo pipefail
purge=false
for arg in "$@"; do
    case $arg in
        --purge) purge=true ;;
        *) printf 'usage: uninstall-agent.sh [--purge]\n' >&2; exit 64 ;;
    esac
done
(( EUID == 0 )) || { printf 'uninstall-agent: run as root\n' >&2; exit 1; }
if systemctl list-unit-files personal-hub-agent.service >/dev/null 2>&1; then
    systemctl disable --now personal-hub-agent.service || true
fi
rm -f -- /etc/systemd/system/personal-hub-agent.service /usr/local/bin/personal-hub-agent
rm -f -- /usr/local/sbin/update-personal-hub-agent /usr/local/libexec/personal-hub-agent/upgrade-agent.sh
systemctl daemon-reload || true
if [[ $purge == true ]]; then
    rm -rf -- /etc/personal-hub-agent /var/lib/personal-hub-agent
    if id -u personal-hub-agent >/dev/null 2>&1; then
        userdel personal-hub-agent || true
    fi
    printf 'Removed personal-hub-agent, configuration, spool, and service user.\n'
else
    printf 'Removed personal-hub-agent binary and unit. Config (/etc/personal-hub-agent) and spool (/var/lib/personal-hub-agent) preserved.\n'
fi
