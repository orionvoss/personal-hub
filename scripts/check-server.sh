#!/usr/bin/env bash
# Repeatable phase 1-7 and source-layout acceptance. Every service/database lives under our /tmp directory.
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
cd -- "$project_root"

for tool in sqlite3 curl timeout; do
    command -v "$tool" > /dev/null || { printf 'Missing acceptance tool: %s\n' "$tool" >&2; exit 1; }
done
printf 'Acceptance UTC: %s\n' "$(date -u +%FT%TZ)"
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked -- --nocapture
cargo build --locked --target-dir "$project_root/target"
binary="$project_root/target/debug/personal-hub"

check_dir=$(mktemp -d /tmp/personal-hub-server-check.XXXXXXXX)
launch_dir="$check_dir/launch area"
mkdir -- "$launch_dir"
server_pid=
log=
address=

cleanup() {
    if [[ -n "$server_pid" ]]; then
        kill -TERM "$server_pid" 2>/dev/null || true
        wait "$server_pid" 2>/dev/null || true
    fi
    if [[ "$check_dir" == /tmp/personal-hub-server-check.* && -d "$check_dir" && ! -L "$check_dir" ]]; then
        rm -rf -- "$check_dir"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

fail() {
    printf 'FAIL: %s\n' "$*" >&2
    if [[ -n "$log" && -f "$log" ]]; then
        cat -- "$log" >&2
    fi
    exit 1
}

expect_failure() {
    local bind=$1 expected=$2 db_path=${3-"$check_dir/failure.sqlite3"} status
    local failure_log="$check_dir/failure.log"
    if timeout 10 env PERSONAL_HUB_BIND="$bind" PERSONAL_HUB_DB_PATH="$db_path" \
        "$binary" > "$failure_log" 2>&1; then
        fail "invalid configuration, database or occupied address unexpectedly succeeded"
    else
        status=$?
    fi
    [[ "$status" == 1 ]] || { cat -- "$failure_log" >&2; fail "expected exit 1, got $status"; }
    grep -Fq -- "$expected" "$failure_log" || {
        cat -- "$failure_log" >&2
        fail "missing error context: $expected"
    }
    grep -Fq 'Personal Hub exited with an error' "$failure_log" || fail "missing failure exit log"
    if grep -Fq 'HTTP server listening' "$failure_log"; then
        fail "failed startup announced HTTP readiness"
    fi
}

start_server() {
    local label=$1 attempt db_line http_line
    log="$check_dir/$label.log"
    (
        # The default-path test also stays inside an explicitly isolated temporary cwd.
        cd -- "$launch_dir"
        unset PERSONAL_HUB_BIND PERSONAL_HUB_DB_PATH
        if (( $# >= 2 )); then export PERSONAL_HUB_BIND=$2; fi
        if (( $# >= 3 )); then export PERSONAL_HUB_DB_PATH=$3; fi
        exec "$binary"
    ) > "$log" 2>&1 &
    server_pid=$!
    for attempt in {1..200}; do
        kill -0 "$server_pid" 2>/dev/null || fail "server exited before readiness"
        address=$(sed -n 's/.*HTTP server listening address=\(127\.0\.0\.[12]:[0-9][0-9]*\).*/\1/p' "$log")
        if [[ -n "$address" ]]; then
            grep -Fq 'starting Personal Hub' "$log" || fail "missing startup log"
            db_line=$(grep -nF 'database ready' "$log" | cut -d: -f1)
            http_line=$(grep -nF 'HTTP server listening' "$log" | cut -d: -f1)
            [[ -n "$db_line" && "$db_line" -lt "$http_line" ]] || fail "database was not ready before HTTP"
            return
        fi
        sleep 0.05
    done
    fail "server did not become ready within 10 seconds"
}

check_health() {
    local actual
    actual=$(curl --noproxy '*' --fail --silent --show-error --max-time 3 \
        --output "$check_dir/health.json" --write-out '%{http_code} %{content_type}' \
        "http://$address/health") || fail "health request failed"
    [[ "$actual" == '200 application/json' ]] || fail "unexpected health metadata: $actual"
    [[ "$(cat -- "$check_dir/health.json")" == '{"status":"ok"}' ]] || fail "unexpected JSON body"
    [[ "$(wc -c < "$check_dir/health.json")" == 15 ]] || fail "unexpected JSON body length"
    [[ "$(curl --noproxy '*' --silent --show-error --max-time 3 --output /dev/null --write-out '%{http_code}' "http://$address/missing")" == 404 ]] || fail "unknown route was not 404"
    [[ "$(curl --noproxy '*' --silent --show-error --max-time 3 --request POST --output /dev/null --write-out '%{http_code}' "http://$address/health")" == 405 ]] || fail "POST /health was not 405"
    printf 'PASS health: %s; %s; exact 15-byte {"status":"ok"}; 404/405\n' "$address" "$actual"
}

check_page_assets() {
    local route source expected actual actual_hash source_hash
    for route in / /calendar /assets/calendar.css /assets/calendar.js; do
        case "$route" in
            /|/calendar) source=calendar.html; expected='text/html; charset=utf-8' ;;
            /assets/calendar.css) source=calendar.css; expected='text/css; charset=utf-8' ;;
            /assets/calendar.js) source=calendar.js; expected='text/javascript; charset=utf-8' ;;
        esac
        actual=$(curl --noproxy '*' --fail --silent --show-error --max-time 3 \
            --output "$check_dir/page-asset" --write-out '%{http_code} %{content_type}' \
            "http://$address$route") || fail "page resource request failed: $route"
        actual_hash=$(sha256sum -- "$check_dir/page-asset")
        source_hash=$(sha256sum -- "$project_root/web/$source")
        [[ "$actual" == "200 $expected" ]] || fail "unexpected page resource metadata: $route"
        [[ "${actual_hash%% *}" == "${source_hash%% *}" ]] \
            || fail "embedded page resource differs from source: $route"
    done
    printf 'PASS page resources: /, /calendar, CSS and JavaScript match web/ checksums with correct content types\n'
}

stop_server() {
    local attempt status
    kill -INT "$server_pid"
    for attempt in {1..100}; do
        if ! kill -0 "$server_pid" 2>/dev/null; then break; fi
        sleep 0.05
    done
    kill -0 "$server_pid" 2>/dev/null && fail "SIGINT shutdown exceeded 5 seconds"
    if wait "$server_pid"; then status=0; else status=$?; fi
    server_pid=
    [[ "$status" == 0 ]] || fail "SIGINT exit status was $status"
    grep -Fq 'Ctrl+C received; shutting down' "$log" || fail "missing shutdown log"
    grep -Fq 'Personal Hub stopped' "$log" || fail "missing successful exit log"
    if curl --noproxy '*' --fail --silent --max-time 1 "http://$address/health" > /dev/null 2>&1; then
        fail "server still answers after shutdown"
    fi
    printf 'PASS SIGINT: exit=0; shutdown/exit logs present; listener released\n'
}

sql_expect() {
    local db_path=$1 sql=$2 expected=$3 actual
    actual=$(sqlite3 -batch -bail "$db_path" "$sql") || fail "SQLite assertion query failed"
    [[ "$actual" == "$expected" ]] || fail "unexpected SQLite fixture result"
}

seed_v1() {
    local db_path=$1
    {
        printf 'BEGIN;\n'
        cat -- "$project_root/migrations/0001_storage_probe.sql"
        printf 'PRAGMA application_id=1346917698;\nPRAGMA user_version=1;\n'
        printf "INSERT INTO _storage_probe (id, value) VALUES (17, 'old fixture');\nCOMMIT;\n"
    } | sqlite3 -batch -bail "$db_path"
}

for bind in invalid '' 'localhost:3000' '127.0.0.1:65536' $'\xff'; do
    expect_failure "$bind" PERSONAL_HUB_BIND
done
printf 'PASS invalid bind: exit=1 with configuration context (5 cases)\n'

for db_path in '' ' ' ':memory:' 'file:hub.db' $'\xff'; do
    expect_failure '127.0.0.1:0' PERSONAL_HUB_DB_PATH "$db_path"
done
printf 'PASS invalid DB configuration: exit=1; no fallback or HTTP readiness (5 cases)\n'

# Unset both variables to exercise default bind and DB path in the temporary launch directory.
start_server default
default_db="$launch_dir/data/personal-hub.sqlite3"
first_pid=$server_pid
[[ "$address" == '127.0.0.1:3000' ]] || fail "default address was $address"
[[ -f "$default_db" ]] || fail "default file database was not created under launch cwd"
grep -Fq -- "path=$default_db schema_version=10" "$log" || fail "missing resolved database path/version log"
sql_expect "$default_db" 'PRAGMA user_version; SELECT count(*) FROM _storage_probe; SELECT count(*) FROM todos; SELECT count(*) FROM events; SELECT count(*) FROM calendar_series;' $'10\n0\n0\n0\n0'
printf 'PASS initialization: schema=10; internal probe, todos, events and series are empty; DB ready before HTTP\n'
check_health
check_page_assets
expect_failure "$address" "cannot bind HTTP listener to $address: Address already in use" "$default_db"
check_health
printf 'PASS occupied port: exit=1 with address/OS context; original server remains healthy\n'

# sqlite3 is an existing auxiliary process, not a hidden mode in the service.
sqlite3 -batch -bail "$default_db" "INSERT INTO _storage_probe (id, value, revision) VALUES (42, 'cross-process fixture', 7);"
stop_server
start_server restarted '127.0.0.1:0' "$default_db"
second_pid=$server_pid
[[ "$first_pid" != "$second_pid" ]] || fail "server process did not change"
sql_expect "$default_db" 'SELECT id, value, revision FROM _storage_probe;' '42|cross-process fixture|7'
if grep -Fq 'database migrations committed' "$log"; then fail "completed migrations were repeated"; fi
check_health
stop_server
printf 'PASS cross-process persistence: server PID %s -> %s; probe id/revision retained; schema=10; migrations not repeated\n' "$first_pid" "$second_pid"

start_server configured '127.0.0.2:0' 'custom data/hub file.sqlite3'
custom_db="$launch_dir/custom data/hub file.sqlite3"
[[ "$address" == 127.0.0.2:* && "$address" != '127.0.0.2:0' ]] || fail "custom bind did not take effect"
[[ -f "$custom_db" ]] || fail "relative database path with spaces was not used"
grep -Fq -- "path=$custom_db schema_version=10" "$log" || fail "custom path log is wrong"
sql_expect "$custom_db" 'SELECT count(*) FROM _storage_probe;' 0
check_health
stop_server
printf 'PASS custom relative DB path with spaces: resolved against isolated launch cwd; parents created\n'

upgrade_db="$check_dir/upgrade.sqlite3"
seed_v1 "$upgrade_db"
start_server upgraded '127.0.0.1:0' "$upgrade_db"
sql_expect "$upgrade_db" 'PRAGMA user_version; SELECT id, value, revision FROM _storage_probe;' $'10\n17|old fixture|1'
check_health
stop_server
printf 'PASS real startup migration: version 1 -> 10; old row retained; revision defaults to 1\n'

blocked="$check_dir/parent is a file"
printf 'retained file' > "$blocked"
before=$(sha256sum -- "$blocked")
expect_failure '127.0.0.1:0' "database $blocked/hub.db:" "$blocked/hub.db"
[[ "$(sha256sum -- "$blocked")" == "$before" ]] || fail "blocking parent file changed"
expect_failure '127.0.0.1:0' 'not a regular file' "$check_dir"

corrupt="$check_dir/corrupt.sqlite3"
printf 'not a SQLite database; retained fixture' > "$corrupt"
before=$(sha256sum -- "$corrupt")
expect_failure '127.0.0.1:0' 'not a database' "$corrupt"
[[ "$(sha256sum -- "$corrupt")" == "$before" ]] || fail "corrupt input was modified"
printf 'PASS unusable DB paths and corrupt file: exit=1; path/operation context; files retained; no HTTP readiness\n'

future="$check_dir/future.sqlite3"
sqlite3 -batch -bail "$future" 'PRAGMA application_id=1346917698; PRAGMA user_version=99;'
before=$(sha256sum -- "$future")
expect_failure '127.0.0.1:0' 'unsupported database version 99' "$future"
[[ "$(sha256sum -- "$future")" == "$before" ]] || fail "future database changed"

foreign="$check_dir/foreign.sqlite3"
sqlite3 -batch -bail "$foreign" "CREATE TABLE unrelated (value TEXT); INSERT INTO unrelated VALUES ('retained fixture');"
before=$(sha256sum -- "$foreign")
expect_failure '127.0.0.1:0' 'unrecognized database identity/schema' "$foreign"
[[ "$(sha256sum -- "$foreign")" == "$before" ]] || fail "foreign database changed"
printf 'PASS unknown/future DB: exit=1; files byte-for-byte unchanged; no HTTP readiness\n'

failed_migration="$check_dir/failed-migration.sqlite3"
seed_v1 "$failed_migration"
# Simulate a conflicting old schema using only a disposable fixture.
sqlite3 -batch -bail "$failed_migration" 'ALTER TABLE _storage_probe ADD COLUMN revision INTEGER NOT NULL DEFAULT 9;'
before=$(sqlite3 -batch -bail "$failed_migration" '.dump')
expect_failure '127.0.0.1:0' 'migration 0002_probe_revision (version 2) failed' "$failed_migration"
[[ "$(sqlite3 -batch -bail "$failed_migration" '.dump')" == "$before" ]] || fail "failed migration partially changed schema/data"
sql_expect "$failed_migration" 'PRAGMA user_version; SELECT id, value, revision FROM _storage_probe;' $'1\n17|old fixture|9'
printf 'PASS startup migration failure: exit=1; version=1 and complete schema/data retained; no HTTP readiness\n'
printf 'server-check=passed; test services stopped; temporary databases/side files removed on exit\n'
CHECK
