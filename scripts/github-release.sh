#!/usr/bin/env bash
# Sourced by personal-hubctl after validating the local installation prefix.
phub_github_get() {
    curl --disable --fail --silent --show-error --location \
        --proto '=https' --proto-redir '=https' --max-redirs 5 --connect-timeout 10 "$@"
}

phub_github_install() (
    local base=$1 label=$2 expected=$3
    local directory=personal-hub-$label archive digest candidate checksums
    local mode owner size day time member extra
    archive=$directory.tar.gz
    stage=$(mktemp -d "$prefix/run/.github-release.XXXXXXXX")
    trap '[[ -d $stage && ! -L $stage && $(realpath -- "$stage") == "$stage" ]] && rm -rf -- "$stage"' EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM

    phub_github_get --max-time 300 --output "$stage/$archive" "$base/download/$label/$archive" \
        || phub_die 'could not download the selected GitHub release'
    digest=$(sha256sum -- "$stage/$archive")
    [[ ${digest%% *} == "$expected" ]] || phub_die 'GitHub release archive checksum mismatch'

    mkdir -m 700 "$stage/unpacked"
    LC_ALL=C TAR_OPTIONS= tar -tzvf "$stage/$archive" --numeric-owner --quoting-style=escape >"$stage/members"
    while read -r mode owner size day time member extra; do
        [[ ( $mode == -* || $mode == d* ) && -z $extra &&
            $member == "$directory/"* && $member =~ ^[A-Za-z0-9._/-]+$ &&
            /$member/ != *'/../'* ]] || phub_die 'invalid entry in GitHub release archive'
    done <"$stage/members"
    TAR_OPTIONS= tar -xzf "$stage/$archive" --no-same-owner --no-same-permissions -C "$stage/unpacked"
    candidate=$stage/unpacked/$directory
    [[ -f $candidate/VERSION && $(cat -- "$candidate/VERSION") == "$label" && -f $candidate/SHA256SUMS ]] \
        || phub_die 'GitHub release version or package manifest is missing or inconsistent'
    checksums=$(phub_release_checksums "$candidate")
    [[ $checksums == "$(cat -- "$candidate/SHA256SUMS")" ]] \
        || phub_die 'GitHub release package contents do not match SHA256SUMS'

    "$payload/scripts/personal-hubctl" --prefix "$prefix" upgrade "$candidate"
)

phub_github_release() {
    local action=$1 requested=${2:-} route=latest/download
    local base=https://github.com/orionvoss/personal-hub/releases
    local label_pattern='[A-Za-z0-9][A-Za-z0-9._-]{0,63}'
    local manifest expected label current
    (($# <= 2)) || phub_die "$action takes at most one release label"
    if (($# == 2)); then
        [[ $requested =~ ^$label_pattern$ ]] || phub_die 'invalid GitHub release label'
        route=download/$requested
    fi
    [[ $(uname -s) == Linux && $(uname -m) == x86_64 ]] \
        || phub_die 'GitHub packages are available for Linux x86_64'
    phub_need curl
    phub_binary
    current=${release##*/}

    manifest=$(phub_github_get --max-time 30 --max-filesize 1024 "$base/$route/personal-hub-linux-x86_64.sha256") \
        || phub_die 'could not read the Linux x86_64 checksum from the public GitHub release'
    [[ $manifest =~ ^([0-9a-f]{64})\ \ personal-hub-($label_pattern)\.tar\.gz$ ]] \
        || phub_die 'invalid GitHub release checksum format'
    expected=${BASH_REMATCH[1]}
    label=${BASH_REMATCH[2]}
    [[ -z $requested || $requested == "$label" ]] || phub_die 'GitHub release label does not match the checksum asset'

    printf 'installed=%s\ngithub_release=%s\n' "$current" "$label"
    if [[ ${current%-*} == "$label" ]]; then
        [[ $action != upgrade-github || ! -f $prefix/run/upgrade-blocked ]] \
            || phub_die 'the selected release is already installed; inspect the unfinished upgrade with diagnose'
        printf 'update=up_to_date\n'
    else
        printf 'update=available\n'
        if [[ $action == upgrade-github ]]; then
            (phub_config; phub_stopped)
            phub_need tar
            phub_need sha256sum
            phub_github_install "$base" "$label" "$expected"
        fi
    fi
}
