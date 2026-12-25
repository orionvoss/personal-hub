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
            "SELECT json_array(singleton,time_zone) FROM hub_settings",
            "SELECT json_array(id,version,deleted,data) FROM time_projects ORDER BY id",
            "SELECT json_array(sequence,project_id,version,deleted,project_data,receipt_namespace) FROM object_changes ORDER BY sequence",
            "SELECT json_array(receipt_namespace,request_id,request_json,response_status,response_json) FROM project_requests ORDER BY receipt_namespace,request_id",
            "SELECT json_array(name,seq) FROM sqlite_sequence ORDER BY name",
        ],
    )
}

pub(crate) fn todo_history(connection: &Connection) -> Vec<Vec<String>> {
    let mut history = historical_state(connection);
    for sql in [
        "SELECT json_array(id,version,deleted,title,completed) FROM todos ORDER BY id",
        "SELECT json_array(sequence,entity_type,todo_id,title,completed) FROM object_changes ORDER BY sequence",
        "SELECT json_array(receipt_namespace,request_id,request_json,response_status,response_json) FROM todo_requests ORDER BY receipt_namespace,request_id",
    ] {
        history.push(sql_rows(connection, sql));
    }
    history
}

pub(crate) fn check_pruned_backup(f: &Fixture) {
    for keep in ["2", "0"] {
        let output = f.admin(&["prune-history", keep]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let path = f.directory.path().join(format!("pruned-{keep}"));
        backup_ok(f, "create", &f.db, Some(&path));
        if keep == "0" {
            assert_corruptions_rejected(
                f,
                &path,
                &[(
                    "bad-checkpoint",
                    "UPDATE history_checkpoint SET digest=lower(hex(randomblob(32)))",
                )],
            );
        }
    }
}
