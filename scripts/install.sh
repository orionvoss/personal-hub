#!/usr/bin/env bash
# Install/update one private prefix. No host account, systemd or proxy changes.
set -euo pipefail
umask 077
source_root=$(cd -- "$(dirname -- "$(readlink -f -- "$0")")/.." && pwd -P)
source "$source_root/deploy/common.sh"
prefix= executable=$source_root/bin/personal-hub version= upgrade=false
while (($#)); do
    case $1 in
        --prefix|--binary|--version)
            (($# >= 2)) || phub_die 'option requires a value'
            case $1 in --prefix) prefix=$2;; --binary) executable=$2;; --version) version=$2;; esac
            shift 2 ;;
        --upgrade) upgrade=true; shift ;;
        *) phub_die 'usage: install.sh --prefix ABS [--binary ABS] [--version LABEL] [--upgrade]' ;;
    esac
done
for dependency in realpath stat install flock sha256sum mktemp; do phub_need "$dependency"; done
phub_absolute "$prefix"; phub_absolute "$executable"
[[ -f $executable && -x $executable ]] || phub_die 'provide an executable Linux binary';
if [[ -z $version && -f $source_root/VERSION ]]; then version=$(cat "$source_root/VERSION"); fi
version=${version:-$(date -u +%Y%m%dT%H%M%SZ)}
[[ $version =~ ^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$ ]] || phub_die 'invalid release label';
digest=$(sha256sum -- "$executable"); digest=${digest%% *}
release_id=$version-${digest:0:12}
if [[ $upgrade == true ]]; then
    phub_prefix; phub_lock; phub_config; phub_binary; phub_stopped
    old_binary=$binary
else
    [[ ! -e $prefix && ! -L $prefix ]] || phub_die 'first installation requires a new prefix; use --upgrade for an existing installation';
    [[ -d $(dirname -- "$prefix") ]] || phub_die 'prefix parent must already exist';
    mkdir -m 700 -- "$prefix"
    for dir in config data backups restores run logs releases bin; do mkdir -m 700 "$prefix/$dir"; done
    printf 'personal-hub-prefix-v1\n' >"$prefix/.personal-hub-install"
    phub_lock
    while IFS= read -r line || [[ -n $line ]]; do
        case $line in
            PERSONAL_HUB_DB_PATH=*) printf 'PERSONAL_HUB_DB_PATH=%s/data/personal-hub.sqlite3\n' "$prefix" ;;
            PERSONAL_HUB_MAIL_KEY_FILE=*) printf 'PERSONAL_HUB_MAIL_KEY_FILE=%s/config/mail.key\n' "$prefix" ;;
            *) printf '%s\n' "$line" ;;
        esac
    done <"$source_root/deploy/personal-hub.env.example" >"$prefix/config/personal-hub.env"
fi
[[ ! -e $prefix/releases/$release_id ]] || phub_die 'release label/hash already installed; choose a new label';
prepared=$(mktemp -d "$prefix/releases/.prepare.XXXXXX")
phub_payload "$source_root" "$prepared" "$executable"
printf '%s\n' "$release_id" >"$prepared/VERSION"
if [[ -f $source_root/SOURCE.txt ]]; then
    install -m 600 "$source_root/SOURCE.txt" "$prepared/SOURCE.txt"
else
    printf 'Source: https://github.com/orionvoss/personal-hub\nBuild: cargo build --release --locked\nBinary SHA-256: %s\n' "$digest" >"$prepared/SOURCE.txt"
fi
mv -T -- "$prepared" "$prefix/releases/$release_id"
new_binary=$prefix/releases/$release_id/bin/personal-hub
if [[ $upgrade == true && -e $PERSONAL_HUB_DB_PATH ]]; then
    [[ -f $PERSONAL_HUB_DB_PATH ]] || phub_die 'database path is not a regular file';
    backup=$prefix/backups/pre-upgrade-$(date -u +%Y%m%dT%H%M%SZ)-$$
    "$old_binary" backup create "$PERSONAL_HUB_DB_PATH" "$backup"
    "$old_binary" backup check "$backup"
    "$new_binary" backup check "$backup"
    printf 'Upgrade backup: %s\n' "$backup"
    # Even an interrupted upgrade must not silently launch the older binary on
    # a possibly newer database. Recovery is deliberate, into a separate path.
    printf 'Upgrade started; inspect upgrade outcome before starting.\n' >"$prefix/run/upgrade-blocked"
    trap 'code=$?; if ((code)); then printf "Upgrade did not finish; check the selected release and backup. No rollback performed.\n" >&2; fi' EXIT
    printf 'Opening the selected database with the new binary; owner status checks the current schema.\n'
    "$new_binary" owner status
fi
if [[ $upgrade == true ]]; then
    probe_db=${PERSONAL_HUB_PROBE_DB_PATH:-$(dirname -- "$PERSONAL_HUB_DB_PATH")/probe.sqlite3}
    if [[ -f $probe_db ]]; then
        probe_backup=$prefix/backups/pre-upgrade-probe-$(date -u +%Y%m%dT%H%M%SZ)-$$.sqlite3
        "$new_binary" probe backup "$probe_db" "$probe_backup"
        printf 'Probe upgrade backup: %s\n' "$probe_backup"
    fi
fi
switch=$(mktemp -d "$prefix/.switch.XXXXXX")
ln -s "releases/$release_id" "$switch/current"
mv -Tf -- "$switch/current" "$prefix/current"
rmdir -- "$switch"
if [[ $upgrade == false ]]; then ln -s ../current/scripts/personal-hubctl "$prefix/bin/personal-hubctl"; fi
rm -f -- "$prefix/run/upgrade-blocked"
printf 'Installed release %s. Configuration, data and mail key preserved; service is stopped.\n' "$release_id"
printf 'Control: %s/bin/personal-hubctl\n' "$prefix"
if [[ $upgrade == false ]]; then printf 'No database or keys initialized. Review private configuration, then run owner init in a local terminal.\n'; fi
