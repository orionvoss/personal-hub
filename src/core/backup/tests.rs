use super::{
    check, create, restore,
    storage::{MANIFEST, PENDING, SNAPSHOT, digest, immutable, output_path, publish, stage_in},
    validation,
};
use rusqlite::Connection;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use tempfile::{Builder, TempDir};

fn fixture() -> (TempDir, PathBuf, PathBuf) {
    let directory = Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let source = directory.path().join("source.sqlite3");
    let mut connection = Connection::open(&source).unwrap();
    crate::core::storage::upgrade(&mut connection).unwrap();
    connection
        .execute_batch("UPDATE owner_login_limit SET attempts=7;")
        .unwrap();
    connection.close().unwrap();
    let artifact = directory.path().join("snapshot");
    create(
        &source,
        &artifact,
        crate::modules::SYNC_ENTITIES,
        crate::modules::BACKUP_DOMAINS,
    )
    .unwrap();
    (directory, source, artifact)
}

fn files(path: &Path) -> Vec<(OsString, Vec<u8>)> {
    let mut files: Vec<_> = fs::read_dir(path)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (entry.file_name(), fs::read(entry.path()).unwrap())
        })
        .collect();
    files.sort_by(|left, right| left.0.cmp(&right.0));
    files
}

fn rewrite_manifest(artifact: &Path, update: impl FnOnce(&mut serde_json::Value)) {
    let path = artifact.join(MANIFEST);
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    update(&mut manifest);
    fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();
}

fn rehash(artifact: &Path) {
    let path = artifact.join(SNAPSHOT);
    let hash = digest(&mut File::open(&path).unwrap()).unwrap();
    let size = fs::metadata(path).unwrap().len();
    rewrite_manifest(artifact, |manifest| {
        manifest["snapshot_sha256"] = serde_json::json!(hash);
        manifest["snapshot_bytes"] = serde_json::json!(size);
    });
}

#[test]
fn valid_backup_is_read_only_private_and_restorable_with_special_path_characters() {
    let (directory, source, artifact) = fixture();
    let before_source = fs::read(&source).unwrap();
    let before = files(&artifact);
    check(
        &artifact,
        crate::modules::SYNC_ENTITIES,
        crate::modules::BACKUP_DOMAINS,
    )
    .unwrap();
    assert_eq!(files(&artifact), before);
    assert_eq!(fs::read(&source).unwrap(), before_source);
    assert_eq!(
        fs::metadata(&artifact).unwrap().permissions().mode() & 0o777,
        0o700
    );
    for name in [SNAPSHOT, MANIFEST] {
        assert_eq!(
            fs::metadata(artifact.join(name))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    let special = directory.path().join("space % ? # 中文");
    restore(
        &artifact,
        &special,
        crate::modules::SYNC_ENTITIES,
        crate::modules::BACKUP_DOMAINS,
    )
    .unwrap();
    let connection = immutable(&special.join(SNAPSHOT)).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT attempts FROM owner_login_limit", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        7
    );
    assert_eq!(
        validation::database(
            &connection,
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .unwrap()
        .high,
        0
    );
    assert_eq!(files(&artifact), before);
}

#[test]
fn backup_creation_rejects_inconsistent_source_before_publication() {
    let (directory, source, original) = fixture();
    let old_backup = files(&original);
    let connection = Connection::open(&source).unwrap();
    connection
        .execute(
            "INSERT INTO time_projects(id,version,deleted,data) VALUES('unlogged',1,0,'{}')",
            [],
        )
        .unwrap();
    connection.close().unwrap();
    let original_source = fs::read(&source).unwrap();
    let candidate = directory.path().join("must-not-publish");
    assert!(
        create(
            &source,
            &candidate,
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
    assert!(!candidate.exists());
    assert_eq!(files(&original), old_backup);
    assert_eq!(fs::read(&source).unwrap(), original_source);
    assert!(fs::read_dir(directory.path()).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .as_bytes()
            .starts_with(PENDING.as_bytes())
    }));
}

#[test]
fn malformed_and_incompatible_artifacts_are_rejected_without_changes() {
    for case in [
        "missing-manifest",
        "missing-snapshot",
        "invalid-json",
        "duplicate-field",
        "unknown-field",
        "missing-field",
        "future-format",
        "foreign-manifest",
        "future-manifest-schema",
        "invalid-time",
        "bad-digest",
        "truncated",
        "corrupt-rehashed",
        "foreign-database",
        "future-database",
        "old-schema",
        "missing-table",
        "extra-trigger",
        "foreign-key",
        "broken-sequence",
        "symlink",
        "invalid-generation",
        "invalid-backup-id",
        "invalid-digest",
        "extra-wal",
    ] {
        let (directory, source, artifact) = fixture();
        let snapshot = artifact.join(SNAPSHOT);
        match case {
            "missing-manifest" => fs::remove_file(artifact.join(MANIFEST)).unwrap(),
            "missing-snapshot" => fs::remove_file(&snapshot).unwrap(),
            "invalid-json" => fs::write(artifact.join(MANIFEST), b"{broken").unwrap(),
            "duplicate-field" => {
                let text = fs::read_to_string(artifact.join(MANIFEST)).unwrap();
                fs::write(
                    artifact.join(MANIFEST),
                    text.replacen('{', "{\"application\":\"personal-hub\",", 1),
                )
                .unwrap();
            }
            "unknown-field" => rewrite_manifest(&artifact, |value| {
                value["path"] = serde_json::json!("../../unrelated")
            }),
            "missing-field" => rewrite_manifest(&artifact, |value| {
                value.as_object_mut().unwrap().remove("snapshot_sha256");
            }),
            "future-format" => rewrite_manifest(&artifact, |value| {
                value["backup_format_version"] = serde_json::json!(99)
            }),
            "foreign-manifest" => rewrite_manifest(&artifact, |value| {
                value["application"] = serde_json::json!("another-app")
            }),
            "future-manifest-schema" => rewrite_manifest(&artifact, |value| {
                value["schema_version"] = serde_json::json!(99)
            }),
            "invalid-time" => rewrite_manifest(&artifact, |value| {
                value["created_at_utc"] = serde_json::json!("2026-99-99T00:00:00Z")
            }),
            "bad-digest" => rewrite_manifest(&artifact, |value| {
                value["snapshot_sha256"] = serde_json::json!("0".repeat(64))
            }),
            "invalid-generation" => rewrite_manifest(&artifact, |value| {
                value["sync_generation"] = serde_json::json!("x".repeat(64))
            }),
            "invalid-backup-id" => rewrite_manifest(&artifact, |value| {
                value["backup_id"] = serde_json::json!("bad")
            }),
            "invalid-digest" => rewrite_manifest(&artifact, |value| {
                value["snapshot_sha256"] = serde_json::json!("x".repeat(64))
            }),
            "truncated" => OpenOptions::new()
                .write(true)
                .open(&snapshot)
                .unwrap()
                .set_len(4096)
                .unwrap(),
            "corrupt-rehashed" => {
                fs::write(&snapshot, vec![b'x'; 4096]).unwrap();
                rehash(&artifact);
            }
            "symlink" => {
                fs::remove_file(&snapshot).unwrap();
                symlink(&source, &snapshot).unwrap();
            }
            "extra-wal" => {
                fs::write(artifact.join("database.sqlite3-wal"), b"not part of format").unwrap()
            }
            sql_case => {
                let connection = Connection::open(&snapshot).unwrap();
                connection.execute_batch(match sql_case {
                    "foreign-database" => "PRAGMA application_id=7;",
                    "future-database" => "PRAGMA user_version=99;",
                    "old-schema" => "PRAGMA user_version=3;",
                    "missing-table" => "DROP TABLE project_requests;",
                    "extra-trigger" => "CREATE TRIGGER unknown_change AFTER INSERT ON todos BEGIN SELECT 1; END;",
                    "foreign-key" => "PRAGMA foreign_keys=OFF; INSERT INTO object_changes(entity_type,project_id,version,deleted,project_data,receipt_namespace) VALUES('project','missing',1,0,'{}','missing');",
                    "broken-sequence" => "INSERT INTO sqlite_sequence(name,seq) VALUES('object_changes',7);",
                    _ => panic!("unhandled validation case"),
                }).unwrap();
                connection.close().unwrap();
                rehash(&artifact);
            }
        }
        let before = files(&artifact);
        let source_before = fs::read(&source).unwrap();
        assert!(
            check(
                &artifact,
                crate::modules::SYNC_ENTITIES,
                crate::modules::BACKUP_DOMAINS
            )
            .is_err(),
            "accepted case: {case}"
        );
        let target = directory.path().join("rejected-restore");
        assert!(
            restore(
                &artifact,
                &target,
                crate::modules::SYNC_ENTITIES,
                crate::modules::BACKUP_DOMAINS
            )
            .is_err(),
            "restored case: {case}"
        );
        assert!(!target.exists());
        assert_eq!(files(&artifact), before, "modified artifact case: {case}");
        assert_eq!(fs::read(&source).unwrap(), source_before);
        assert!(!directory.path().join("data").exists());
        assert!(!fs::read_dir(directory.path()).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .as_bytes()
                .starts_with(PENDING.as_bytes())
        }));
    }
}

#[test]
fn conflicts_aliases_and_nonexistent_sources_preserve_existing_paths() {
    let (directory, source, artifact) = fixture();
    let source_before = fs::read(&source).unwrap();
    let artifact_before = files(&artifact);
    assert!(
        create(
            &source,
            &artifact,
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
    assert!(
        restore(
            &artifact,
            &artifact,
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
    assert!(
        restore(
            &artifact,
            &artifact.join("new"),
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
    assert!(
        restore(
            &artifact,
            &source,
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
    let alias = directory.path().join("alias");
    symlink(&artifact, &alias).unwrap();
    assert!(
        restore(
            &artifact,
            &alias,
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
    assert!(
        check(
            &alias,
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
    let dangling = directory.path().join("dangling");
    symlink(directory.path().join("absent"), &dangling).unwrap();
    assert!(
        create(
            &source,
            &dangling,
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
    assert!(
        restore(
            &artifact,
            &dangling,
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
    let new = directory.path().join("new");
    assert!(
        create(
            &directory.path().join("missing.sqlite3"),
            &new,
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
    assert!(!new.exists());
    assert!(!directory.path().join("missing.sqlite3").exists());
    let blocker = directory.path().join("blocker");
    fs::write(&blocker, b"keep").unwrap();
    assert!(
        create(
            &source,
            &blocker.join("new"),
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
    assert!(
        restore(
            &artifact,
            &blocker.join("new"),
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
    assert_eq!(fs::read(&blocker).unwrap(), b"keep");
    let existing_directory = directory.path().join("existing-directory");
    fs::create_dir(&existing_directory).unwrap();
    assert!(
        restore(
            &artifact,
            &existing_directory,
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
    assert!(existing_directory.read_dir().unwrap().next().is_none());
    assert_eq!(fs::read(&source).unwrap(), source_before);
    assert_eq!(files(&artifact), artifact_before);
}

#[test]
fn atomic_publication_refuses_a_target_created_after_preflight() {
    let directory = Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let target = output_path(&directory.path().join("race")).unwrap();
    let stage = stage_in(directory.path()).unwrap();
    let stage_name = stage.path().to_owned();
    fs::write(stage.path().join("prepared"), b"complete").unwrap();
    fs::create_dir(&target).unwrap();
    fs::write(target.join("user-file"), b"retained").unwrap();
    assert!(publish(stage, &target).is_err());
    assert_eq!(fs::read(target.join("user-file")).unwrap(), b"retained");
    assert!(!target.join("prepared").exists());
    assert!(!stage_name.exists());
}

#[test]
fn pending_directories_are_never_accepted_as_published_backups() {
    let (directory, _source, artifact) = fixture();
    let pending = directory.path().join(format!("{PENDING}interrupted"));
    fs::rename(&artifact, &pending).unwrap();
    assert!(
        check(
            &pending,
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
    assert!(
        restore(
            &pending,
            &directory.path().join("new"),
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS
        )
        .is_err()
    );
}

#[test]
fn inconsistent_records_changes_receipts_are_rejected_even_with_recomputed_checksums() {
    for case in [
        "record",
        "change",
        "missing-receipt",
        "duplicate-receipt",
        "request",
        "response",
    ] {
        let (_directory, _source, artifact) = fixture();
        let connection = Connection::open(artifact.join(SNAPSHOT)).unwrap();
        let encoded = r#"{"kind":"project","title":"fixture","description":null,"start_date":null,"end_date":null,"parent_id":null}"#;
        let data: serde_json::Value = serde_json::from_str(encoded).unwrap();
        connection
            .execute_batch("INSERT INTO receipt_namespaces(id) VALUES('A');")
            .unwrap();
        connection
            .execute("INSERT INTO time_projects VALUES('one',1,0,?1)", [encoded])
            .unwrap();
        connection.execute("INSERT INTO object_changes(entity_type,project_id,version,deleted,project_data,receipt_namespace) VALUES('project','one',1,0,?1,'A')",[serde_json::to_string_pretty(&data).unwrap()]).unwrap();
        let request = format!(
            r#"{{"request_id":"first","project_id":"one","base_version":0,"operation":{{"type":"create","data":{encoded}}}}}"#
        );
        let response = serde_json::json!({"project":{"id":"one","version":1,"deleted":false,"data":data},"sequence":1});
        connection
            .execute(
                "INSERT INTO project_requests VALUES('A','first',?1,200,?2,0)",
                (format!("  {request}  "), response.to_string()),
            )
            .unwrap();
        connection.close().unwrap();
        rewrite_manifest(&artifact, |value| {
            value["high_watermark"] = serde_json::json!(1)
        });
        rehash(&artifact);
        check(
            &artifact,
            crate::modules::SYNC_ENTITIES,
            crate::modules::BACKUP_DOMAINS,
        )
        .unwrap();
        let connection = Connection::open(artifact.join(SNAPSHOT)).unwrap();
        match case {
            "record" => {
                connection
                    .execute(
                        "UPDATE time_projects SET data=json_set(data,'$.title',?1)",
                        ["inconsistent"],
                    )
                    .unwrap();
            }
            "change" => {
                connection
                    .execute(
                        "UPDATE object_changes SET project_data=json_set(project_data,'$.title',?1)",
                        ["inconsistent"],
                    )
                    .unwrap();
            }
            "missing-receipt" => {
                connection
                    .execute("DELETE FROM project_requests", [])
                    .unwrap();
            }
            "duplicate-receipt" => {
                let mut request: serde_json::Value = serde_json::from_str(&request).unwrap();
                request["request_id"] = serde_json::json!("second");
                connection
                    .execute(
                        "INSERT INTO project_requests VALUES('A','second',?1,200,?2,0)",
                        (request.to_string(), response.to_string()),
                    )
                    .unwrap();
            }
            "request" => {
                let mut request: serde_json::Value = serde_json::from_str(&request).unwrap();
                request["base_version"] = serde_json::json!(3);
                connection
                    .execute(
                        "UPDATE project_requests SET request_json=?1",
                        [request.to_string()],
                    )
                    .unwrap();
            }
            "response" => {
                let mut response = response.clone();
                response["project"]["data"]["title"] = serde_json::json!("inconsistent");
                connection
                    .execute(
                        "UPDATE project_requests SET response_json=?1",
                        [response.to_string()],
                    )
                    .unwrap();
            }
            _ => unreachable!(),
        }
        connection.close().unwrap();
        rehash(&artifact);
        let before = files(&artifact);
        assert!(
            check(
                &artifact,
                crate::modules::SYNC_ENTITIES,
                crate::modules::BACKUP_DOMAINS
            )
            .is_err(),
            "accepted inconsistent transaction: {case}"
        );
        assert!(
            files(&artifact) == before,
            "validation modified inconsistent backup"
        );
    }
}

#[test]
fn historical_backup_upgrades_only_the_private_restore() {
    for version in [30, 32] {
        check_historical_restore(version);
    }
}
fn check_historical_restore(source_version: i32) {
    use crate::modules::{BACKUP_DOMAINS, SYNC_ENTITIES};
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join(format!("v{source_version}"));
    let db = Connection::open(&source).unwrap();
    db.execute_batch(include_str!("../../../migrations/initial.sql"))
        .unwrap();
    db.pragma_update(None, "application_id", crate::core::storage::APPLICATION_ID)
        .unwrap();
    if source_version == 32 {
        db.execute_batch(include_str!("../../../migrations/031.sql"))
            .unwrap();
        db.execute_batch(include_str!("../../../migrations/032.sql"))
            .unwrap();
    }
    db.pragma_update(None, "user_version", source_version)
        .unwrap();
    db.execute_batch("UPDATE owner_login_limit SET attempts=3")
        .unwrap();
    drop(db);
    let artifact = dir.path().join("backup");
    let target = dir.path().join("restore");
    create(&source, &artifact, SYNC_ENTITIES, BACKUP_DOMAINS).unwrap();
    check(&artifact, SYNC_ENTITIES, BACKUP_DOMAINS).unwrap();
    restore(&artifact, &target, SYNC_ENTITIES, BACKUP_DOMAINS).unwrap();
    for (path, version) in [
        (artifact, source_version),
        (target, crate::core::storage::SCHEMA_VERSION),
    ] {
        let db = immutable(&path.join(SNAPSHOT)).unwrap();
        crate::core::storage::validate_schema(&db, version).unwrap();
        assert_eq!(
            db.query_row("SELECT attempts FROM owner_login_limit", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            3
        );
    }
}
