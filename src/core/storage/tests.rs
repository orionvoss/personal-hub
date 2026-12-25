//! Storage connection safety and migration regressions.
use super::*;
use rusqlite::Connection;
use std::{fs, path::PathBuf};
use tempfile::TempDir;

fn fixture() -> (TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nested data/hub.sqlite3");
    (directory, path)
}

fn version(connection: &Connection) -> i32 {
    connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

fn identity(connection: &Connection) -> i32 {
    connection
        .pragma_query_value(None, "application_id", |row| row.get(0))
        .unwrap()
}

fn rows(connection: &Connection) -> rusqlite::Result<Vec<(i64, String, i64)>> {
    connection
        .prepare("SELECT id, agent, expires_at FROM browser_entries ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
}

#[tokio::test]
async fn initializes_an_empty_file_database_and_parent_directories() {
    let (_directory, path) = fixture();
    let database = Database::open(path.clone()).await.unwrap();
    assert!(path.is_file());
    database
        .call("inspect initialized schema", |connection| {
            assert_eq!(version(connection), SCHEMA_VERSION);
            assert_eq!(identity(connection), APPLICATION_ID);
            assert!(rows(connection)?.is_empty());
            assert!(
                connection.pragma_query_value(None, "foreign_keys", |row| row.get::<_, bool>(0))?
            );
            assert_eq!(
                connection.pragma_query_value(None, "synchronous", |row| row.get::<_, i64>(0))?,
                2
            );
            assert_eq!(
                connection
                    .pragma_query_value(None, "journal_mode", |row| row.get::<_, String>(0))?,
                "wal"
            );
            Ok(())
        })
        .await
        .unwrap();
    Arc::new(database).close().await.unwrap();
}

#[test]
fn rejects_future_negative_foreign_and_unversioned_schemas_without_changing_files() {
    for sql in [
        format!("PRAGMA application_id={APPLICATION_ID}; PRAGMA user_version=99;"),
        format!("PRAGMA application_id={APPLICATION_ID}; PRAGMA user_version=-1;"),
        "PRAGMA application_id=123; PRAGMA user_version=1;".to_owned(),
        "CREATE TABLE unrelated (value TEXT); INSERT INTO unrelated VALUES ('preserved');"
            .to_owned(),
        "PRAGMA user_version=1;".to_owned(),
        format!("PRAGMA application_id={APPLICATION_ID};"),
    ] {
        let (_directory, path) = fixture();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch(&sql).unwrap();
        connection.close().unwrap();
        let before = fs::read(&path).unwrap();
        let error = open_file(&path).unwrap_err();
        assert!(
            error.contains("unsupported database version")
                || error.contains("unrecognized database"),
            "{error}"
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}

#[test]
fn rejects_a_known_version_with_missing_expected_schema() {
    let (_directory, path) = fixture();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let connection = Connection::open(&path).unwrap();
    connection
        .pragma_update(None, "application_id", APPLICATION_ID)
        .unwrap();
    connection
        .pragma_update(None, "user_version", SCHEMA_VERSION)
        .unwrap();
    connection.close().unwrap();
    let before = fs::read(&path).unwrap();
    assert!(
        open_file(&path)
            .unwrap_err()
            .contains("schema does not match")
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[tokio::test]
async fn opening_failures_include_path_and_preserve_existing_files() {
    let (directory, path) = fixture();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let corrupt = b"deliberately not a SQLite database";
    fs::write(&path, corrupt).unwrap();
    let error = Database::open(path.clone()).await.err().unwrap();
    assert!(error.contains(&path.display().to_string()), "{error}");
    assert!(error.contains("not a database"), "{error}");
    assert_eq!(fs::read(&path).unwrap(), corrupt);

    let blocking_file = directory.path().join("parent is a file");
    fs::write(&blocking_file, b"keep").unwrap();
    let error = Database::open(blocking_file.join("hub.db"))
        .await
        .err()
        .unwrap();
    assert!(error.contains("database"), "{error}");
    assert_eq!(fs::read(blocking_file).unwrap(), b"keep");
    let error = Database::open(directory.path().to_owned())
        .await
        .err()
        .unwrap();
    assert!(error.contains("not a regular file"), "{error}");
}

#[tokio::test(flavor = "current_thread")]
async fn sql_runs_on_a_blocking_worker_and_connection_can_be_closed() {
    let (_directory, path) = fixture();
    let runtime_thread = std::thread::current().id();
    let database = Database::open(path).await.unwrap();
    let sql_thread = database
        .call("check SQL thread", |_| Ok(std::thread::current().id()))
        .await
        .unwrap();
    assert_ne!(runtime_thread, sql_thread);
    Arc::new(database).close().await.unwrap();
}

#[test]
fn rejects_current_version_with_missing_sync_schema_without_repairing_it() {
    let (_directory, path) = fixture();
    let connection = open_file(&path).unwrap();
    connection
        .execute_batch("DROP TABLE project_requests;")
        .unwrap();
    connection.close().unwrap();
    let before = fs::read(&path).unwrap();
    assert!(open_file(&path).unwrap_err().contains(&format!(
        "schema does not match database version {SCHEMA_VERSION}"
    )));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn failure_rolls_back_schema_and_identity() {
    let mut db = Connection::open_in_memory().unwrap();
    for sql in [
        "CREATE TABLE partial(id); CREATE TABLE partial(id);",
        "CREATE TABLE partial(id);",
    ] {
        assert!(migrations::initialize(&mut db, sql).is_err());
        assert_eq!((identity(&db), version(&db)), (0, 0));
        assert!(!db.table_exists(None, "partial").unwrap());
    }
    migrations::upgrade(&mut db).unwrap();
    migrations::upgrade(&mut db).unwrap();
}

#[test]
fn schema_accepts_layout_changes_but_requires_constraints_and_index_expressions() {
    let mut db = Connection::open_in_memory().unwrap();
    let equivalent = migrations::INITIAL
        .replace("CHECK (singleton = 1)", "check/* identity */(singleton=1)")
        .replace("CREATE TABLE todos", "CREATE TABLE \"todos\"");
    migrations::initialize(&mut db, &equivalent).unwrap();
    for broken in [
        migrations::INITIAL.replacen("CHECK (singleton = 1)", "", 1),
        migrations::INITIAL.replace("generation TEXT NOT NULL", "generation TEXT"),
        migrations::INITIAL.replace(
            "finance_budget ON finance_entries(json_extract(data,'$.month')",
            "finance_budget ON finance_entries(json_extract(data,'$.date')",
        ),
    ] {
        assert!(
            migrations::initialize(&mut Connection::open_in_memory().unwrap(), &broken).is_err()
        );
    }
}

#[test]
fn populated_v30_upgrades_and_reopens_with_exact_fresh_schema() {
    let (_dir, path) = fixture();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute_batch(migrations::INITIAL).unwrap();
    db.pragma_update(None, "application_id", APPLICATION_ID)
        .unwrap();
    db.execute_batch(
        "PRAGMA user_version=30; INSERT INTO receipt_namespaces(id) VALUES('existing')",
    )
    .unwrap();
    drop(db);
    drop(open_file(&path).unwrap());
    let db = open_file(&path).unwrap();
    assert_eq!(version(&db), SCHEMA_VERSION);
    validate_schema(&db, SCHEMA_VERSION).unwrap();
    assert_eq!(
        db.query_row("SELECT id FROM receipt_namespaces", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "existing"
    );
}
