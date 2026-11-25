//! Backup CLI, immutable snapshots, SQL capture and explicit old-schema fixtures.
use super::*;

pub(crate) fn backup_command(
    fixture: &Fixture,
    action: &str,
    source: &Path,
    target: Option<&Path>,
) -> Command {
    let mut command = fixture.command();
    command.args(["backup", action]).arg(source);
    if let Some(target) = target {
        command.arg(target);
    }
    command
}

pub(crate) fn backup_ok(fixture: &Fixture, action: &str, source: &Path, target: Option<&Path>) {
    let output = backup_command(fixture, action, source, target)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "backup command failed: {action}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!fixture.directory.path().join("data").exists());
}

pub(crate) fn artifact_bytes(path: &Path) -> Vec<Vec<u8>> {
    ["database.sqlite3", "manifest.json"]
        .map(|name| fs::read(path.join(name)).unwrap())
        .to_vec()
}

pub(crate) fn read_snapshot(path: &Path) -> Connection {
    // Generated test paths have no URI metacharacters. Immutable avoids creating side files.
    Connection::open_with_flags(
        format!("file:{}?immutable=1", path.display()),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )
    .unwrap()
}

pub(crate) fn assert_no_pending(fixture: &Fixture) {
    assert!(
        !fs::read_dir(fixture.directory.path())
            .unwrap()
            .any(|entry| entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".personal-hub-pending-"))
    );
    assert!(!fixture.directory.path().join("data").exists());
}

pub(crate) fn rehash_artifact(artifact: &Path) {
    let bytes = fs::read(artifact.join("database.sqlite3")).unwrap();
    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let path = artifact.join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["snapshot_bytes"] = json!(bytes.len());
    manifest["snapshot_sha256"] = json!(hash);
    fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();
}

/// A new private instance, restored through the normal CLI into a new path.
pub(crate) fn restore_fixture(artifact: &Path, directory: &str) -> Fixture {
    let mut fixture = Fixture::new();
    let destination = fixture.directory.path().join(directory);
    backup_ok(&fixture, "restore", artifact, Some(&destination));
    fixture.db = destination.join("database.sqlite3");
    fixture
}

pub(crate) fn copy_artifact_files(source: &Path, destination: &Path) {
    for name in ["database.sqlite3", "manifest.json"] {
        fs::copy(source.join(name), destination.join(name)).unwrap();
    }
}

pub(crate) fn corrupt_and_rehash(source: &Path, target: &Path, sql: &str) {
    if target.exists() {
        fs::remove_dir_all(target).unwrap();
    }
    fs::create_dir_all(target).unwrap();
    copy_artifact_files(source, target);
    let c = Connection::open(target.join("database.sqlite3")).unwrap();
    c.pragma_update(None, "ignore_check_constraints", true)
        .unwrap();
    c.execute_batch(sql).unwrap();
    c.close().unwrap();
    rehash_artifact(target);
}

pub(crate) fn assert_corruptions_rejected(f: &Fixture, artifact: &Path, cases: &[(&str, &str)]) {
    for (i, (name, sql)) in cases.iter().enumerate() {
        let bad = f.directory.path().join(format!("corrupt-{name}"));
        corrupt_and_rehash(artifact, &bad, sql);
        assert!(
            !backup_command(f, "check", &bad, None)
                .output()
                .unwrap()
                .status
                .success(),
            "corrupt backup check must fail: {name}"
        );
        if i == 0 {
            let out = f.directory.path().join(format!("restored-{name}"));
            assert!(
                !backup_command(f, "restore", &bad, Some(&out))
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "corrupt backup restore must fail: {name}"
            );
            assert!(!out.exists());
        }
    }
}

// SQL capture is shared; version-specific queries remain explicit at their call sites.
pub(crate) fn sql_rows(connection: &Connection, sql: &str) -> Vec<String> {
    connection
        .prepare(sql)
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

pub(crate) fn sql_snapshot(connection: &Connection, queries: &[&str]) -> Vec<Vec<String>> {
    queries
        .iter()
        .map(|sql| sql_rows(connection, sql))
        .collect()
}

pub(crate) fn historical_state(connection: &Connection) -> Vec<Vec<String>> {
    sql_snapshot(
        connection,
        &[
            "SELECT json_array(id,value,revision) FROM _storage_probe ORDER BY id",
            "SELECT json_array(id,version,deleted,content) FROM sync_records ORDER BY id",
            "SELECT json_array(sequence,record_id,version,deleted,content,device_id) FROM sync_changes ORDER BY sequence",
            "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM sync_requests ORDER BY device_id,request_id",
            "SELECT json_array(name,seq) FROM sqlite_sequence ORDER BY name",
        ],
    )
}

pub(crate) fn todo_history(connection: &Connection) -> Vec<Vec<String>> {
    let mut history = historical_state(connection);
    for sql in [
        "SELECT json_array(id,version,deleted,title,completed) FROM todos ORDER BY id",
        "SELECT json_array(sequence,entity_type,todo_id,title,completed) FROM sync_changes ORDER BY sequence",
        "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM todo_requests ORDER BY device_id,request_id",
    ] {
        history.push(sql_rows(connection, sql));
    }
    history
}

// Explicit old-schema fixtures preserve the original canonical operations.
pub(crate) fn schema_fourteen_copy(source: &Fixture, target: &Path) {
    schema_prefix_copy(source, target, 14);
}

pub(crate) fn schema_fifteen_copy(source: &Fixture, target: &Path) {
    schema_prefix_copy(source, target, 15);
}

pub(crate) fn schema_twenty_one_copy(source: &Fixture, target: &Path) {
    assert_eq!(
        source.count("SELECT count(*) FROM devices WHERE sync_scope!='all'"),
        0
    );
    schema_prefix_copy(source, target, 21);
}

pub(crate) fn schema_prefix_copy(source: &Fixture, target: &Path, version: i32) {
    if version < 15 {
        assert_eq!(source.count("SELECT count(*) FROM time_projects"), 0);
        assert_eq!(
            source.count("SELECT count(*) FROM todos WHERE relations IS NOT NULL"),
            0
        );
    }
    if version < 16 {
        assert_eq!(
            source.count(
                "SELECT count(*) FROM todos WHERE extra_plans IS NOT NULL OR completed_at IS NOT NULL"
            ),
            0
        );
    }
    let mut c = Connection::open(target).unwrap();
    for sql in [
        include_str!("../../migrations/0001_storage_probe.sql"),
        include_str!("../../migrations/0002_probe_revision.sql"),
        include_str!("../../migrations/0003_device_sync.sql"),
        include_str!("../../migrations/0004_sync_history.sql"),
        include_str!("../../migrations/0005_time_todos.sql"),
        include_str!("../../migrations/0006_calendar_events.sql"),
        include_str!("../../migrations/0007_recurring_events.sql"),
        include_str!("../../migrations/0008_todo_deadlines.sql"),
        include_str!("../../migrations/0009_todo_planning.sql"),
        include_str!("../../migrations/0010_restore_instance.sql"),
        include_str!("../../migrations/0011_finance.sql"),
        include_str!("../../migrations/0012_recurring_bills.sql"),
        include_str!("../../migrations/0013_owner_sessions_conflicts.sql"),
        include_str!("../../migrations/0014_owner_access_key.sql"),
        include_str!("../../migrations/0015_time_projects_subtasks.sql"),
        include_str!("../../migrations/0016_todo_execution.sql"),
        include_str!("../../migrations/0017_recurring_todos.sql"),
        include_str!("../../migrations/0018_vault.sql"),
        include_str!("../../migrations/0019_mail.sql"),
        include_str!("../../migrations/0020_material.sql"),
        include_str!("../../migrations/0021_mail_rule_version.sql"),
    ]
    .into_iter()
    .take(version as usize)
    {
        c.execute_batch(sql).unwrap();
    }
    c.execute(
        "ATTACH DATABASE ?1 AS current",
        [source.db.to_str().unwrap()],
    )
    .unwrap();
    let tables = c
        .prepare("SELECT name FROM main.sqlite_schema WHERE type='table'")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    let tx = c.transaction().unwrap();
    for table in tables {
        assert!(
            table
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        );
        let columns = tx
            .prepare(&format!("PRAGMA main.table_info({table})"))
            .unwrap()
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
            .join(",");
        tx.execute_batch(&format!(
            "DELETE FROM main.{table}; INSERT INTO main.{table}({columns}) SELECT {columns} FROM current.{table};"
        ))
        .unwrap();
    }
    tx.pragma_update(None, "application_id", 0x5048_5542)
        .unwrap();
    tx.pragma_update(None, "user_version", version).unwrap();
    tx.commit().unwrap();
    c.close().unwrap();
}

pub(crate) fn seed_v2(fixture: &Fixture) {
    let connection = fixture.connection();
    connection
        .execute_batch(include_str!("../../migrations/0001_storage_probe.sql"))
        .unwrap();
    connection
        .execute_batch(include_str!("../../migrations/0002_probe_revision.sql"))
        .unwrap();
    connection
        .execute_batch(
            "PRAGMA application_id=1346917698; PRAGMA user_version=2;
         INSERT INTO _storage_probe (id, value, revision) VALUES (17, 'old fixture', 7);",
        )
        .unwrap();
}

pub(crate) fn legacy_canonical(body: &Value) -> String {
    let operation = if body["operation"]["type"] == "put" {
        format!(
            r#"{{"type":"put","content":{}}}"#,
            body["operation"]["content"]
        )
    } else {
        r#"{"type":"delete"}"#.to_owned()
    };
    format!(
        r#"{{"request_id":{},"record_id":{},"base_version":{},"operation":{}}}"#,
        body["request_id"], body["record_id"], body["base_version"], operation
    )
}

pub(crate) fn seed_v4(f: &Fixture) -> PathBuf {
    seed_v2(f);
    let c = f.connection();
    c.execute_batch(include_str!("../../migrations/0003_device_sync.sql"))
        .unwrap();
    c.execute_batch(include_str!("../../migrations/0004_sync_history.sql"))
        .unwrap();
    let token = format!("phub1.legacy-A.{}", "1".repeat(64));
    let header = f.header(
        "legacy-A.header",
        &format!("Authorization: Bearer {token}\n"),
    );
    c.execute(
        "INSERT INTO devices(id,token_hash,acknowledged_cursor) VALUES('legacy-A',?1,4)",
        [Sha256::digest(token.as_bytes()).as_slice()],
    )
    .unwrap();
    c.execute(
        "INSERT INTO devices(id,token_hash,revoked) VALUES('legacy-B',?1,1)",
        [Sha256::digest(b"independent fixture").as_slice()],
    )
    .unwrap();
    c.execute_batch(
        "PRAGMA user_version=4;
        INSERT INTO sync_records VALUES('live',2,0,'version two'),('gone',2,1,NULL);",
    )
    .unwrap();
    for (key, id, version, deleted, content, body) in [
        (
            "create-live",
            "live",
            1,
            false,
            Some("version one"),
            put("create-live", "live", 0, "version one"),
        ),
        (
            "update-live",
            "live",
            2,
            false,
            Some("version two"),
            put("update-live", "live", 1, "version two"),
        ),
        (
            "create-gone",
            "gone",
            1,
            false,
            Some("gone"),
            put("create-gone", "gone", 0, "gone"),
        ),
        (
            "delete-gone",
            "gone",
            2,
            true,
            None,
            delete("delete-gone", "gone", 1),
        ),
    ] {
        c.execute(
            "INSERT INTO sync_changes(record_id,version,deleted,content,device_id) VALUES(?1,?2,?3,?4,'legacy-A')",
            (id, version, deleted, content),
        )
        .unwrap();
        let response = json!({"record":{"id":id,"version":version,"deleted":deleted,"content":content},"sequence":c.last_insert_rowid()});
        c.execute(
            "INSERT INTO sync_requests VALUES('legacy-A',?1,?2,200,?3)",
            (key, legacy_canonical(&body), response.to_string()),
        )
        .unwrap();
    }
    let conflict = json!({"error":"version_conflict","current":{"id":"live","version":2,"deleted":false,"content":"version two"}});
    c.execute(
        "INSERT INTO sync_requests VALUES('legacy-A','conflict',?1,409,?2)",
        (
            legacy_canonical(&put("conflict", "live", 1, "stale")),
            conflict.to_string(),
        ),
    )
    .unwrap();
    c.close().unwrap();
    header
}
