#!/usr/bin/env bash
# Finite installation/control helpers. User configuration is data, never sourced.
phub_die() { printf 'personal-hub: %s\n' "$*" >&2; exit 1; }
phub_need() { command -v "$1" >/dev/null || phub_die "required command missing: $1"; }
phub_absolute() {
    [[ $1 == /* && $1 != / && $1 != *$'\n'* && $1 != *$'\r'* && $(realpath -m -- "$1") == "$1" ]] || phub_die 'use a canonical absolute path without symlink components';
}
phub_private() {
    [[ -e $1 && ! -L $1 && $(stat -c %u -- "$1") == "$EUID" ]] || phub_die 'private installation object has wrong owner or type';
    local mode
    mode=$(stat -c %a -- "$1")
    (( (8#$mode & 077) == 0 )) || phub_die 'installation/configuration must not grant group or other permissions';
}
phub_prefix() {
    phub_absolute "$prefix"
    [[ -d $prefix && -f $prefix/.personal-hub-install ]] || phub_die 'not a Personal Hub installation';
    phub_private "$prefix"; phub_private "$prefix/.personal-hub-install"
    [[ $(cat -- "$prefix/.personal-hub-install") == personal-hub-prefix-v1 ]] || phub_die 'unknown installation format';
    local dir
    for dir in config data backups restores run logs releases bin; do
        [[ -d $prefix/$dir ]] || phub_die 'incomplete installation'; phub_private "$prefix/$dir"
    done
}
phub_lock() {
    [[ ! -L $prefix/run/admin.lock ]] || phub_die 'invalid administration lock';
    exec 9>"$prefix/run/admin.lock"
    flock -n 9 || phub_die 'another administrative command is running';
}
phub_config() {
    local file=$prefix/config/personal-hub.env line key value name
    [[ -f $file ]] || phub_die 'configuration file missing'; phub_private "$file"
    for name in ${!PERSONAL_HUB_@}; do unset "$name"; done
    while IFS= read -r line || [[ -n $line ]]; do
        [[ -z $line || $line == \#* ]] && continue
        [[ $line != *$'\r'* && $line == *=* ]] || phub_die 'invalid configuration line';
        key=${line%%=*}; value=${line#*=}
        case $key in
            PERSONAL_HUB_DB_PATH|PERSONAL_HUB_BIND|PERSONAL_HUB_PUBLIC_ORIGIN|PERSONAL_HUB_AGENT_ORIGIN|PERSONAL_HUB_PROBE_DB_PATH|PERSONAL_HUB_PROBE_KEY_FILE|PERSONAL_HUB_MAIL_KEY_FILE|PERSONAL_HUB_MAIL_ALLOW_LOOPBACK_HTTP|PERSONAL_HUB_MAIL_GRAPH_CLIENT_ID|PERSONAL_HUB_MAIL_GRAPH_CLIENT_SECRET|PERSONAL_HUB_MAIL_GRAPH_TENANT|PERSONAL_HUB_MAIL_GRAPH_REDIRECT_URI|PERSONAL_HUB_MAIL_GRAPH_BASE|PERSONAL_HUB_MAIL_GRAPH_AUTH_ORIGIN) ;;
            PERSONAL_HUB_MAIL_GMAIL_CLIENT_ID|PERSONAL_HUB_MAIL_GMAIL_CLIENT_SECRET|PERSONAL_HUB_MAIL_GMAIL_REDIRECT_URI|PERSONAL_HUB_MAIL_GMAIL_BASE|PERSONAL_HUB_MAIL_GMAIL_AUTH_ORIGIN|PERSONAL_HUB_MAIL_GMAIL_TOKEN_ORIGIN) ;;
            PERSONAL_HUB_MAIL_HOSTED_IMAP_HOST|PERSONAL_HUB_MAIL_HOSTED_IMAP_PORT|PERSONAL_HUB_MAIL_HOSTED_IMAP_TLS|PERSONAL_HUB_MAIL_HOSTED_BINARY|PERSONAL_HUB_MAIL_HOSTED_CONFIG_FILE|PERSONAL_HUB_MAIL_HOSTED_DOMAINS) ;;
            # Keep upgrades compatible with private configuration from schema 23.
            PERSONAL_HUB_MAIL_HOSTED_WEBAPI_BASE|PERSONAL_HUB_MAIL_CLOUD_ORIGINS|PERSONAL_HUB_MAIL_CLOUD_ATTACHMENT_ORIGINS|PERSONAL_HUB_MAIL_CLOUD_ATTACHMENT_BASE) continue ;;
            *) phub_die 'unknown configuration key' ;;
        esac
        if [[ -n $value ]]; then export "$key=$value"; fi
    done <"$file"
    [[ -n ${PERSONAL_HUB_DB_PATH:-} && -n ${PERSONAL_HUB_BIND:-} ]] || phub_die 'database path and bind are required';
    phub_absolute "$PERSONAL_HUB_DB_PATH"
    [[ $PERSONAL_HUB_DB_PATH == "$prefix/"* && ! -L $PERSONAL_HUB_DB_PATH ]] || phub_die 'managed database must remain inside this prefix';
    if [[ -n ${PERSONAL_HUB_PROBE_DB_PATH:-} ]]; then
        phub_absolute "$PERSONAL_HUB_PROBE_DB_PATH"
        [[ $PERSONAL_HUB_PROBE_DB_PATH == "$prefix/"* && ! -L $PERSONAL_HUB_PROBE_DB_PATH ]] || phub_die 'managed probe database must remain inside this prefix';
    fi
    if [[ -n ${PERSONAL_HUB_PROBE_KEY_FILE:-} ]]; then
        phub_absolute "$PERSONAL_HUB_PROBE_KEY_FILE"
        [[ $PERSONAL_HUB_PROBE_KEY_FILE == "$prefix/"* && ! -L $PERSONAL_HUB_PROBE_KEY_FILE ]] || phub_die 'managed probe key must remain inside this prefix';
    fi
    [[ $PERSONAL_HUB_BIND =~ ^127\.0\.0\.1:([1-9][0-9]{0,4})$ || $PERSONAL_HUB_BIND =~ ^\[::1\]:([1-9][0-9]{0,4})$ ]] || phub_die 'managed bind must be 127.0.0.1 or [::1] with a nonzero port';
    (( 10#${BASH_REMATCH[1]} <= 65535 )) || phub_die 'invalid bind port';
}
phub_binary() {
    [[ -L $prefix/current ]] || phub_die 'current release link missing';
    release=$(readlink -f -- "$prefix/current")
    [[ $release == "$prefix/releases/"* && -d $release ]] || phub_die 'current release escapes installation';
    binary=$release/bin/personal-hub
    [[ -f $binary && -x $binary && ! -L $binary ]] || phub_die 'current binary missing';
}
phub_ticks() {
    local stat rest
    [[ -r /proc/$1/stat ]] || return 1
    stat=$(cat "/proc/$1/stat") || return 1
    rest=${stat##*) }; read -r -a phub_stat_fields <<<"$rest"
    [[ ${phub_stat_fields[0]} != Z ]] || return 1
    printf '%s' "${phub_stat_fields[19]}"
}
phub_process() {
    process_state=stopped
    [[ -e $prefix/run/process ]] || return 0
    phub_private "$prefix/run/process"
    mapfile -t phub_process_record <"$prefix/run/process"
    [[ ${#phub_process_record[@]} == 4 && ${phub_process_record[0]} =~ ^[1-9][0-9]*$ ]] || phub_die 'invalid process record';
    pid=${phub_process_record[0]}
    local ticks identity item matched=false
    ticks=$(phub_ticks "$pid") || return 0
    [[ $ticks == "${phub_process_record[1]}" ]] || return 0
    process_state=identity_mismatch
    identity=$(stat -Lc '%d:%i' "/proc/$pid/exe" 2>/dev/null) || return 0
    [[ $identity == "${phub_process_record[2]}" && ${phub_process_record[3]} == "$PERSONAL_HUB_DB_PATH" ]] || return 0
    while IFS= read -r -d '' item; do
        if [[ $item == "PERSONAL_HUB_DB_PATH=$PERSONAL_HUB_DB_PATH" ]]; then matched=true; fi
    done <"/proc/$pid/environ"
    [[ $matched == true ]] && process_state=running
    return 0
}
phub_stopped() { phub_process; [[ $process_state == stopped ]] || phub_die 'stop the managed service first; never upgrade a running or unidentified process'; }
phub_record() {
    local target=$1 temp ticks
    ticks=$(phub_ticks "$target") || phub_die 'server exited before process registration';
    temp=$(mktemp "$prefix/run/.process.XXXXXX")
    printf '%s\n%s\n%s\n%s\n' "$target" "$ticks" "$(stat -Lc '%d:%i' "$binary")" "$PERSONAL_HUB_DB_PATH" >"$temp"
    mv -T -- "$temp" "$prefix/run/process"
}
phub_stop() {
    phub_process
    [[ $process_state != identity_mismatch ]] || phub_die 'process identity mismatch; nothing was signalled';
    if [[ $process_state == running ]]; then
        kill -INT "$pid"
        local attempt
        for ((attempt=0; attempt<300; attempt++)); do
            sleep .1; phub_process
            [[ $process_state == stopped ]] && break
            [[ $process_state == running ]] || phub_die 'process identity changed during shutdown';
        done
        [[ $process_state == stopped ]] || phub_die 'graceful shutdown timed out; process left intact';
    fi
    rm -f -- "$prefix/run/process"
}
phub_release_checksums() (
    cd -- "$1"
    find . -type f ! -name SHA256SUMS -print0 | LC_ALL=C sort -z | xargs -0 sha256sum
)
phub_payload() {
    local source=$1 dest=$2 executable=$3 doc
    install -d -m 700 "$dest/bin" "$dest/scripts" "$dest/deploy" "$dest/deploy/mail" "$dest/deploy/agent" "$dest/deploy/dual-vps" "$dest/docs" "$dest/docs/android" "$dest/licenses"
    install -m 700 "$executable" "$dest/bin/personal-hub"
    for doc in install.sh personal-hubctl github-release.sh update-personal-hub package-release.sh check-install.sh mail-download-mox.sh package-agent-release.sh install-agent.sh upgrade-agent.sh uninstall-agent.sh; do
        [[ ! -f $source/scripts/$doc ]] || install -m 700 "$source/scripts/$doc" "$dest/scripts/$doc"
    done
    for doc in common.sh personal-hub.env.example personal-hub.service Caddyfile; do
        install -m 600 "$source/deploy/$doc" "$dest/deploy/$doc"
    done
    for doc in personal-hub-agent.service; do
        [[ ! -f $source/deploy/agent/$doc ]] || install -m 600 "$source/deploy/agent/$doc" "$dest/deploy/agent/$doc"
    done
    for doc in Caddyfile.b.example wg0-a.conf.example wg0-b.conf.example nftables-a.conf.example caddy-wg.conf.example; do
        [[ ! -f $source/deploy/dual-vps/$doc ]] || install -m 600 "$source/deploy/dual-vps/$doc" "$dest/deploy/dual-vps/$doc"
    done
    for doc in dns.zone.example mox.conf.example personal-hub-mail.env.example personal-hub-mail.service personal-hub.slice personal-hub-slice.conf caddy-slice.conf; do
        install -m 600 "$source/deploy/mail/$doc" "$dest/deploy/mail/$doc"
    done
    # Current-document allowlist: never package ignored environment reports/data.
    for doc in 01-product-scope.md 02-architecture.md 26-owner-access-sync-design.md native-clients.md selfhost-mail.md operations.md development.md deployment.md performance.md mcp.md mail.md material.md vault.md web.md time.md finance.md probe.md; do
        [[ ! -f $source/docs/$doc ]] || install -m 600 "$source/docs/$doc" "$dest/docs/$doc"
    done
    [[ ! -f $source/docs/android/mail-providers.md ]] || install -m 600 "$source/docs/android/mail-providers.md" "$dest/docs/android/mail-providers.md"
    # Required notices travel with the styles embedded in the executable.
    for doc in README.md basecoat-1.1.0.txt tailwindcss-4.3.1.txt; do
        install -m 600 "$source/licenses/$doc" "$dest/licenses/$doc"
    done
    install -m 600 "$source/README.md" "$dest/README.md"
}
