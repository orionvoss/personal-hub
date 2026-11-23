//! Startup/exit contracts formerly checked by a second shell process/HTTP harness.
use super::*;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

fn healthy(f: &Fixture, s: &Server) {
    let r = request(f, &s.address, None, "GET", "/health", None);
    assert_eq!(r.status, 200);
    assert!(
        r.headers
            .to_ascii_lowercase()
            .contains("content-type: application/json\r\n")
    );
    assert!(r.bytes == br#"{"status":"ok"}"#);
    assert_eq!(r.bytes.len(), 15);
}
fn failure(command: Command, expected: &str) {
    let mut timeout = Command::new("timeout");
    timeout
        .arg("10")
        .arg(command.get_program())
        .args(command.get_args());
    timeout.current_dir(command.get_current_dir().unwrap());
    for (key, value) in command.get_envs() {
        if let Some(value) = value {
            timeout.env(key, value);
        } else {
            timeout.env_remove(key);
        }
    }
    let output = timeout.output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(1),
        "startup must fail with exit 1"
    );
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(
        log.contains(expected),
        "missing failure context: {expected}"
    );
    assert!(log.contains("Personal Hub exited with an error"));
    assert!(!log.contains("HTTP server listening"));
}
#[test]
fn startup_defaults_restart_occupied_port_and_relative_paths_use_owned_processes() {
    let mut f = Fixture::new();
    let launch = f.directory.path().join("launch area");
    fs::create_dir(&launch).unwrap();
    f.db = launch.join("data/personal-hub.sqlite3");
    let mut command = f.command();
    command
        .current_dir(&launch)
        .env_remove("PERSONAL_HUB_DB_PATH")
        .env_remove("PERSONAL_HUB_BIND");
    let mut s = Server::start_command(&f, command);
    assert_eq!(s.address, "127.0.0.1:3000");
    assert!(f.db.is_file());
    assert_eq!(f.count("PRAGMA user_version"), SCHEMA_VERSION);
    for table in ["_storage_probe", "todos", "events", "calendar_series"] {
        assert_eq!(f.count(&format!("SELECT count(*) FROM {table}")), 0);
    }
    let log = fs::read_to_string(&s.log).unwrap();
    assert!(log.contains(&format!(
        "path={} schema_version={SCHEMA_VERSION}",
        f.db.display()
    )));
    assert!(log.contains("starting Personal Hub"));
    assert!(log.find("database ready").unwrap() < log.find("HTTP server listening").unwrap());
    healthy(&f, &s);
    assert_eq!(
        request(&f, &s.address, None, "GET", "/missing", None).status,
        404
    );
    assert_eq!(
        request(&f, &s.address, None, "POST", "/health", None).status,
        405
    );
    let mut occupied = f.command();
    occupied.env("PERSONAL_HUB_BIND", &s.address);
    failure(
        occupied,
        &format!(
            "cannot bind HTTP listener to {}: Address already in use",
            s.address
        ),
    );
    healthy(&f, &s);
    f.connection()
        .execute(
            "INSERT INTO _storage_probe(id,value,revision) VALUES(42,'cross-process fixture',7)",
            [],
        )
        .unwrap();
    let old_pid = s.pid;
    s.stop();
    let mut s = Server::start(&f);
    assert_ne!(old_pid, s.pid);
    assert_eq!(
        f.rows("SELECT id||'|'||value||'|'||revision FROM _storage_probe"),
        ["42|cross-process fixture|7"]
    );
    assert!(
        !fs::read_to_string(&s.log)
            .unwrap()
            .contains("database migrations committed")
    );
    healthy(&f, &s);
    s.stop();
    f.db = launch.join("custom data/hub file.sqlite3");
    let mut command = f.command();
    command
        .current_dir(&launch)
        .env("PERSONAL_HUB_DB_PATH", "custom data/hub file.sqlite3")
        .env("PERSONAL_HUB_BIND", "127.0.0.2:0");
    let mut s = Server::start_command(&f, command);
    assert!(s.address.starts_with("127.0.0.2:") && !s.address.ends_with(":0"));
    assert!(f.db.is_file());
    assert!(fs::read_to_string(&s.log).unwrap().contains(&format!(
        "path={} schema_version={SCHEMA_VERSION}",
        f.db.display()
    )));
    assert_eq!(f.count("SELECT count(*) FROM _storage_probe"), 0);
    healthy(&f, &s);
    s.stop();
}
#[test]
fn startup_configuration_and_unusable_databases_fail_without_fallback_or_file_changes() {
    let f = Fixture::new();
    for value in [
        OsString::from("localhost:3000"),
        OsString::from_vec(vec![0xff]),
    ] {
        let mut command = f.command();
        command.env("PERSONAL_HUB_BIND", value);
        failure(command, "PERSONAL_HUB_BIND");
        assert!(!f.db.exists());
    }
    for value in [
        OsString::from(""),
        OsString::from(":memory:"),
        OsString::from_vec(vec![0xff]),
    ] {
        let mut command = f.command();
        command.env("PERSONAL_HUB_DB_PATH", value);
        failure(command, "PERSONAL_HUB_DB_PATH");
        assert!(!f.db.exists());
    }
    let blocked = f.directory.path().join("parent is a file");
    fs::write(&blocked, b"retained file").unwrap();
    let mut command = f.command();
    command.env("PERSONAL_HUB_DB_PATH", blocked.join("hub.db"));
    failure(command, &format!("database {}/hub.db:", blocked.display()));
    assert!(fs::read(&blocked).unwrap() == b"retained file");
    let mut command = f.command();
    command.env("PERSONAL_HUB_DB_PATH", f.directory.path());
    failure(command, "not a regular file");
    let corrupt = f.directory.path().join("corrupt.sqlite3");
    fs::write(&corrupt, b"not a SQLite database; retained fixture").unwrap();
    for (path, context) in [
        (corrupt, "not a database"),
        (
            f.directory.path().join("future.sqlite3"),
            "unsupported database version 99",
        ),
        (
            f.directory.path().join("foreign.sqlite3"),
            "unrecognized database identity/schema",
        ),
    ] {
        if context.starts_with("unsupported") {
            Connection::open(&path)
                .unwrap()
                .execute_batch("PRAGMA application_id=1346917698; PRAGMA user_version=99;")
                .unwrap();
        } else if context.starts_with("unrecognized") {
            Connection::open(&path).unwrap().execute_batch("CREATE TABLE unrelated(value TEXT); INSERT INTO unrelated VALUES('retained fixture');").unwrap();
        }
        let bytes = fs::read(&path).unwrap();
        let mut command = f.command();
        command.env("PERSONAL_HUB_DB_PATH", &path);
        failure(command, context);
        assert!(
            fs::read(&path).unwrap() == bytes,
            "failed startup changed its input"
        );
    }
    assert!(!f.directory.path().join("data").exists());
}
#[test]
fn startup_schema_one_upgrade_and_failed_pending_migration_preserve_old_rows() {
    for fail in [false, true] {
        let f = Fixture::new();
        let c = f.connection();
        c.execute_batch(include_str!("../../../migrations/0001_storage_probe.sql"))
            .unwrap();
        c.execute_batch("PRAGMA application_id=1346917698; PRAGMA user_version=1; INSERT INTO _storage_probe(id,value) VALUES(17,'old fixture');").unwrap();
        if fail {
            c.execute_batch(
                "ALTER TABLE _storage_probe ADD COLUMN revision INTEGER NOT NULL DEFAULT 9;",
            )
            .unwrap();
            let queries = [
                "SELECT json_array(type,name,tbl_name,rootpage,sql) FROM sqlite_schema ORDER BY type,name",
                "SELECT json_array(id,value,revision) FROM _storage_probe ORDER BY id",
                "SELECT CAST(user_version AS TEXT) FROM pragma_user_version",
            ];
            let before = sql_snapshot(&c, &queries);
            failure(
                f.command(),
                "migration 0002_probe_revision (version 2) failed",
            );
            assert!(sql_snapshot(&f.connection(), &queries) == before);
            assert_eq!(f.count("PRAGMA user_version"), 1);
        } else {
            drop(c);
            let mut s = Server::start(&f);
            assert_eq!(f.count("PRAGMA user_version"), SCHEMA_VERSION);
            assert_eq!(
                f.rows("SELECT id||'|'||value||'|'||revision FROM _storage_probe"),
                ["17|old fixture|1"]
            );
            healthy(&f, &s);
            s.stop();
        }
    }
    // Verify v2/v3 legacy sync state upgrade and atomic rollback on mid-migration failure.
    let v3 = Fixture::new();
    seed_v2(&v3);
    let c = v3.connection();
    c.execute_batch(include_str!("../../../migrations/0003_device_sync.sql"))
        .unwrap();
    c.execute_batch("PRAGMA user_version=3; INSERT INTO devices(id,token_hash,acknowledged_cursor) VALUES('legacy',zeroblob(32),1);
        INSERT INTO sync_records VALUES('one',1,0,'fixture');
        INSERT INTO sync_changes(record_id,version,deleted,content,device_id) VALUES('one',1,0,'fixture','legacy');").unwrap();
    c.execute("INSERT INTO sync_requests VALUES(?1,?2,?3,200,?4)", (
        "legacy", "legacy-create", put("legacy-create", "one", 0, "fixture").to_string(),
        json!({"record":{"id":"one","version":1,"deleted":false,"content":"fixture"},"sequence":1}).to_string(),
    )).unwrap();
    let before = historical_state(&c);
    let legacy_hash: Vec<u8> = c
        .query_row("SELECT token_hash FROM devices", [], |row| row.get(0))
        .unwrap();
    c.close().unwrap();
    let mut first = Server::start(&v3);
    assert_eq!(v3.count("PRAGMA user_version"), SCHEMA_VERSION);
    assert!(historical_state(&v3.connection()) == before);
    assert_eq!(
        v3.connection()
            .query_row("SELECT token_hash FROM devices", [], |row| row
                .get::<_, Vec<u8>>(0))
            .unwrap(),
        legacy_hash
    );
    assert_eq!(v3.count("SELECT acknowledged_cursor FROM devices"), 1);
    assert_eq!(v3.count("SELECT baseline_required FROM devices"), 0);
    let schema_version = v3.count("PRAGMA schema_version");
    let generation = v3.generation();
    first.stop();
    let mut second = Server::start(&v3);
    assert_eq!(v3.count("PRAGMA schema_version"), schema_version);
    assert_eq!(v3.generation(), generation);
    second.stop();

    for (version, pre_sql, expected_err) in [
        (
            2,
            "CREATE TABLE sync_changes (legacy TEXT); INSERT INTO sync_changes VALUES ('keep');",
            "migration 0003_device_sync (version 3) failed",
        ),
        (
            3,
            "PRAGMA user_version=3; ALTER TABLE devices ADD COLUMN baseline_required INTEGER;",
            "migration 0004_sync_history (version 4) failed",
        ),
    ] {
        let failed = Fixture::new();
        seed_v2(&failed);
        if version == 3 {
            failed
                .connection()
                .execute_batch(include_str!("../../../migrations/0003_device_sync.sql"))
                .unwrap();
        }
        failed.connection().execute_batch(pre_sql).unwrap();
        let bytes = fs::read(&failed.db).unwrap();
        failure(failed.command(), expected_err);
        assert_eq!(failed.count("PRAGMA user_version"), version);
        assert!(
            fs::read(&failed.db).unwrap() == bytes,
            "failed migration changed the v{version} database"
        );
    }
}
