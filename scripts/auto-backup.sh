# Sourced under the exclusive administration lock. Copied or replaced
# snapshots must not join the retention set.
backup_identity() {
    printf '%s\n' "${1##*/}"
    stat -c '%d:%i:%s:%y' -- "$1" "$1/manifest.json" "$1/database.sqlite3"
}

managed_backup() {
    local path=$1 item identity
    [[ ${path##*/} =~ ^auto-[0-9]{8}T[0-9]{15}Z-[0-9]+$ && ! -L $path && -d $path ]] || return 1
    phub_private "$path"
    for item in "$path.ok" "$path/manifest.json" "$path/database.sqlite3"; do
        [[ ! -L $item && -f $item && $(stat -c %h -- "$item") == 1 ]] || return 1
        phub_private "$item"
    done
    local entries=("$path"/*)
    ((${#entries[@]} == 2)) || return 1
    identity=$(backup_identity "$path") || return 1
    [[ $(cat -- "$path.ok") == "$identity" ]]
}

auto_backup() {
    local keep=$1 root=$prefix/backups/automatic path target i
    export LC_ALL=C TZ=UTC
    [[ $keep =~ ^[1-9][0-9]{0,2}$ ]] || phub_die 'keep must be 1..999'
    [[ ! -e $prefix/run/upgrade-blocked ]] || phub_die 'unfinished upgrade blocks automatic backup'
    [[ -f $PERSONAL_HUB_DB_PATH ]] || phub_die 'database is not initialized'
    [[ ! -L $root ]] || phub_die 'unsafe automatic backup directory'
    [[ -d $root ]] || mkdir -m 700 -- "$root"
    phub_private "$root"
    local stamp
    stamp=$(date -u +%Y%m%dT%H%M%S%NZ)
    target=$root/auto-$stamp-$$
    # create runs the full backup validator before atomic publication.
    "$binary" backup create "$PERSONAL_HUB_DB_PATH" "$target"
    (set -C; backup_identity "$target" >"$target.ok")
    shopt -s nullglob dotglob
    managed_backup "$target" || phub_die 'new automatic backup ownership check failed'
    printf 'Automatic backup: %s\n' "$target"

    local older=()
    for path in "$root"/auto-*; do
        [[ $path != "$target" && $path != *.ok ]] || continue
        managed_backup "$path" && older+=("$path")
    done
    for ((i=0; i+keep<=${#older[@]}; ++i)); do
        path=${older[i]}
        managed_backup "$path" || phub_die 'backup changed before removal'
        rm -- "$path/manifest.json" "$path/database.sqlite3"
        rmdir -- "$path"
        rm -- "$path.ok"
    done
}
