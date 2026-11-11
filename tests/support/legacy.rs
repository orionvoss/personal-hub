//! Explicit old-schema fixtures preserve the original canonical operations.
use super::*;

/// Construct an actual schema-11 file from its original migration prefix, then
/// copy compatible runtime rows byte-for-byte. No production or saved fixture.
pub(crate) fn schema_eleven_copy(source: &Fixture, target: &Path) {
    assert_eq!(
        source
            .count("SELECT count(*) FROM finance_entries WHERE kind IN('bill_plan','bill_period')"),
        0
    );
    schema_prefix_copy(source, target, 11);
}
pub(crate) fn schema_fourteen_copy(source: &Fixture, target: &Path) {
    schema_prefix_copy(source, target, 14);
}
pub(crate) fn schema_fifteen_copy(source: &Fixture, target: &Path) {
    schema_prefix_copy(source, target, 15);
}
pub(crate) fn schema_sixteen_copy(source: &Fixture, target: &Path) {
    assert_eq!(source.count("SELECT count(*) FROM todo_series"), 0);
    assert_eq!(
        source.count("SELECT count(*) FROM todos WHERE source IS NOT NULL OR skipped IS NOT NULL"),
        0
    );
    schema_prefix_copy(source, target, 16);
}
pub(crate) fn schema_twenty_one_copy(source: &Fixture, target: &Path) {
    assert_eq!(
        source.count("SELECT count(*) FROM devices WHERE sync_scope!='all'"),
        0
    );
    schema_prefix_copy(source, target, 21);
}
fn schema_prefix_copy(source: &Fixture, target: &Path, version: i32) {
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
        c.execute("INSERT INTO sync_changes(record_id,version,deleted,content,device_id) VALUES(?1,?2,?3,?4,'legacy-A')",
            (id,version,deleted,content)).unwrap();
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

/// Runtime-only old-layout fixture. Current finance must be empty.
pub(crate) fn pre_finance_schema(f: &Fixture, version: i32) {
    assert!((9..=10).contains(&version));
    assert_eq!(f.count("SELECT count(*) FROM finance_entries"), 0);
    let target = f.directory.path().join("pre-finance.sqlite3");
    schema_prefix_copy(f, &target, version);
    fs::rename(target, &f.db).unwrap();
}
