use super::*;
use super::{
    connection::open_file,
    migrations::{MIGRATIONS, Migration, migrate},
};
use rusqlite::Connection;
use std::{
    fs,
    path::{Path, PathBuf},
};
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

#[test]
fn mail_rule_migration_preserves_receipt_bytes_and_tags_existing_rows_as_one() {
    let mut c = Connection::open_in_memory().unwrap();
    migrate(&mut c, &MIGRATIONS[..20]).unwrap();
    c.execute_batch("INSERT INTO devices(id,token_hash) VALUES('legacy',zeroblob(32));
        INSERT INTO mail_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence)
        VALUES('legacy','old-request','{\"legacy\": true}',409,'{\"error\":\"mail_recipient_required\"}',0);").unwrap();
    let receipt = |c: &Connection| {
        c.query_row(
        "SELECT request_json,response_status,response_json,reference_sequence FROM mail_requests", [],
        |r| Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?))
    ).unwrap()
    };
    let before = receipt(&c);
    let schema = schema_objects(&c).unwrap();
    let mut failing = MIGRATIONS;
    failing[20].sql = Box::leak(
        format!(
            "{}\nCREATE TABLE mail_requests(conflict TEXT);",
            MIGRATIONS[20].sql
        )
        .into_boxed_str(),
    );
    assert!(migrate(&mut c, &failing).is_err());
    assert_eq!(version(&c), 20);
    assert_eq!(schema_objects(&c).unwrap(), schema);
    assert_eq!(receipt(&c), before);
    migrate(&mut c, &MIGRATIONS).unwrap();
    assert_eq!(version(&c), 21);
    assert_eq!(receipt(&c), before);
    assert_eq!(
        c.query_row("SELECT rule_version FROM mail_requests", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert!(
        c.execute("UPDATE mail_requests SET rule_version=3", [])
            .is_err()
    );
}

fn old_database(path: &Path) -> Connection {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut connection = Connection::open(path).unwrap();
    migrate(&mut connection, &MIGRATIONS[..1]).unwrap();
    connection
        .execute(
            "INSERT INTO _storage_probe (id, value) VALUES (17, 'old fixture')",
            [],
        )
        .unwrap();
    connection
}

fn rows(connection: &Connection) -> rusqlite::Result<Vec<(i64, String, i64)>> {
    connection
        .prepare("SELECT id, value, revision FROM _storage_probe ORDER BY id")?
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
                "delete"
            );
            Ok(())
        })
        .await
        .unwrap();
    database.close().await.unwrap();
}

#[test]
fn upgrades_real_version_one_and_does_not_repeat_completed_migrations() {
    let (_directory, path) = fixture();
    let connection = old_database(&path);
    assert_eq!(version(&connection), 1);
    connection.close().unwrap();

    let connection = open_file(&path).unwrap();
    assert_eq!(version(&connection), SCHEMA_VERSION);
    assert_eq!(
        rows(&connection).unwrap(),
        vec![(17, "old fixture".to_owned(), 1)]
    );
    let sqlite_schema_version: i32 = connection
        .pragma_query_value(None, "schema_version", |row| row.get(0))
        .unwrap();
    connection.close().unwrap();

    let connection = open_file(&path).unwrap();
    assert_eq!(version(&connection), SCHEMA_VERSION);
    assert_eq!(
        rows(&connection).unwrap(),
        vec![(17, "old fixture".to_owned(), 1)]
    );
    assert_eq!(
        connection
            .pragma_query_value(None, "schema_version", |row| row.get::<_, i32>(0))
            .unwrap(),
        sqlite_schema_version
    );
}

const FAILING_MIGRATION: Migration = Migration {
    version: 3,
    name: "test_only_failure",
    sql: "CREATE TABLE partial_fixture (value TEXT);
          INSERT INTO partial_fixture VALUES ('must roll back');
          UPDATE _storage_probe SET value='must roll back';
          INSERT INTO table_that_does_not_exist VALUES (1);",
};

#[test]
fn failed_migration_rolls_back_all_pending_versions_and_retains_old_data() {
    let (_directory, path) = fixture();
    let mut connection = old_database(&path);
    let error = migrate(
        &mut connection,
        &[MIGRATIONS[0], MIGRATIONS[1], FAILING_MIGRATION],
    )
    .unwrap_err();
    assert!(error.contains("test_only_failure"), "{error}");
    assert!(connection.is_autocommit());
    connection.close().unwrap();

    let connection = Connection::open(&path).unwrap();
    assert_eq!(version(&connection), 1);
    assert_eq!(identity(&connection), APPLICATION_ID);
    assert_eq!(
        connection
            .query_row("SELECT value FROM _storage_probe WHERE id=17", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap(),
        "old fixture"
    );
    assert!(!connection.table_exists(None, "partial_fixture").unwrap());
    assert!(
        !connection
            .column_exists(None, "_storage_probe", "revision")
            .unwrap()
    );
    connection.close().unwrap();
    // The unmodified production migrations can still upgrade the retained database.
    assert_eq!(version(&open_file(&path).unwrap()), SCHEMA_VERSION);
}

#[test]
fn failed_first_initialization_leaves_no_schema_or_version_marker() {
    let (_directory, path) = fixture();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut connection = Connection::open(&path).unwrap();
    assert!(
        migrate(
            &mut connection,
            &[MIGRATIONS[0], MIGRATIONS[1], FAILING_MIGRATION]
        )
        .is_err()
    );
    connection.close().unwrap();

    let connection = Connection::open(&path).unwrap();
    assert_eq!(version(&connection), 0);
    assert_eq!(identity(&connection), 0);
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM sqlite_schema", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert!(path.is_file());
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
    connection.pragma_update(None, "user_version", 2).unwrap();
    connection.close().unwrap();
    let before = fs::read(&path).unwrap();
    assert!(
        open_file(&path)
            .unwrap_err()
            .contains("schema does not match database version 2")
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
    database.close().await.unwrap();
}

#[test]
fn rejects_current_version_with_missing_sync_schema_without_repairing_it() {
    let (_directory, path) = fixture();
    let connection = open_file(&path).unwrap();
    connection
        .execute_batch("DROP TABLE sync_requests;")
        .unwrap();
    connection.close().unwrap();
    let before = fs::read(&path).unwrap();
    assert!(open_file(&path).unwrap_err().contains(&format!(
        "schema does not match database version {SCHEMA_VERSION}"
    )));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn deadline_migration_failure_rolls_back_all_pending_four_through_eight() {
    let (_directory, path) = fixture();
    let mut connection = old_database(&path);
    migrate(&mut connection, &MIGRATIONS[..4]).unwrap();
    connection
        .execute(
            "UPDATE _storage_probe SET value='retained',revision=3 WHERE id=17",
            [],
        )
        .unwrap();
    let before = fs::read(&path).unwrap();
    let schema = super::schema::schema_objects(&connection).unwrap();
    let mut failing = MIGRATIONS;
    failing[7].sql = Box::leak(
        format!("{}\nCREATE TABLE todos(conflict TEXT);", MIGRATIONS[7].sql).into_boxed_str(),
    );
    let error = migrate(&mut connection, &failing).unwrap_err();
    assert!(error.contains("0008_todo_deadlines"));
    assert_eq!(version(&connection), 4);
    assert!(fs::read(&path).unwrap() == before);
    assert_eq!(super::schema::schema_objects(&connection).unwrap(), schema);
    migrate(&mut connection, &MIGRATIONS).unwrap();
    assert_eq!(version(&connection), SCHEMA_VERSION);
    assert_eq!(
        connection
            .query_row("SELECT revision FROM _storage_probe WHERE id=17", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        3
    );
}

#[test]
fn planning_migration_failure_rolls_back_every_pending_version_four_through_nine() {
    let (_directory, path) = fixture();
    let mut connection = old_database(&path);
    migrate(&mut connection, &MIGRATIONS[..4]).unwrap();
    let before = fs::read(&path).unwrap();
    let schema = super::schema::schema_objects(&connection).unwrap();
    let mut failing = MIGRATIONS;
    failing[8].sql = Box::leak(
        format!("{}\nCREATE TABLE todos(conflict TEXT);", MIGRATIONS[8].sql).into_boxed_str(),
    );
    assert!(
        migrate(&mut connection, &failing)
            .unwrap_err()
            .contains("0009_todo_planning")
    );
    assert_eq!(version(&connection), 4);
    assert_eq!(super::schema::schema_objects(&connection).unwrap(), schema);
    assert!(fs::read(&path).unwrap() == before);
    migrate(&mut connection, &MIGRATIONS).unwrap();
    assert_eq!(version(&connection), SCHEMA_VERSION);
}

#[test]
fn restoration_marker_failure_rolls_back_all_pending_versions_and_preserves_nine_bytes() {
    for from in 4..=9 {
        let (_directory, path) = fixture();
        let mut connection = old_database(&path);
        migrate(&mut connection, &MIGRATIONS[..from]).unwrap();
        let before = fs::read(&path).unwrap();
        let schema = super::schema::schema_objects(&connection).unwrap();
        let mut failing = MIGRATIONS;
        failing[9].sql = "SELECT 1; CREATE TABLE todos(conflict TEXT);";
        assert!(
            migrate(&mut connection, &failing)
                .unwrap_err()
                .contains("0010_restore_instance")
        );
        assert_eq!(version(&connection), from as i32);
        assert_eq!(super::schema::schema_objects(&connection).unwrap(), schema);
        assert_eq!(fs::read(&path).unwrap(), before);
        migrate(&mut connection, &MIGRATIONS).unwrap();
        assert_eq!(version(&connection), SCHEMA_VERSION);
    }
}

#[test]
fn finance_migration_eleven_failure_rolls_back_old_schema_four_through_ten() {
    for from in 4..=10 {
        let (_directory, path) = fixture();
        let mut connection = old_database(&path);
        migrate(&mut connection, &MIGRATIONS[..from]).unwrap();
        let before = fs::read(&path).unwrap();
        let schema = super::schema::schema_objects(&connection).unwrap();
        let mut failing = MIGRATIONS;
        failing[10].sql = Box::leak(
            format!("{}\nCREATE TABLE todos(conflict TEXT);", MIGRATIONS[10].sql).into_boxed_str(),
        );
        assert!(
            migrate(&mut connection, &failing)
                .unwrap_err()
                .contains("0011_finance")
        );
        assert_eq!(version(&connection), from as i32);
        assert_eq!(super::schema::schema_objects(&connection).unwrap(), schema);
        assert_eq!(fs::read(&path).unwrap(), before);
        migrate(&mut connection, &MIGRATIONS).unwrap();
        assert_eq!(version(&connection), SCHEMA_VERSION);
    }
}

#[test]
fn bills_migration_twelve_failure_rolls_back_every_pending_version_four_through_eleven() {
    for from in 4..=11 {
        let (_directory, path) = fixture();
        let mut c = old_database(&path);
        migrate(&mut c, &MIGRATIONS[..from]).unwrap();
        let before = fs::read(&path).unwrap();
        let schema = super::schema::schema_objects(&c).unwrap();
        let mut failing = MIGRATIONS;
        failing[11].sql = Box::leak(
            format!("{}\nCREATE TABLE todos(conflict TEXT);", MIGRATIONS[11].sql).into_boxed_str(),
        );
        assert!(
            migrate(&mut c, &failing)
                .unwrap_err()
                .contains("0012_recurring_bills")
        );
        assert_eq!(version(&c), from as i32);
        assert_eq!(super::schema::schema_objects(&c).unwrap(), schema);
        assert_eq!(fs::read(&path).unwrap(), before);
        migrate(&mut c, &MIGRATIONS).unwrap();
        assert_eq!(version(&c), SCHEMA_VERSION);
    }
}

#[test]
fn owner_migration_thirteen_failure_is_atomic_and_normal_upgrade_keeps_generation_and_devices() {
    for from in 4..=12 {
        let (_directory, path) = fixture();
        let mut c = old_database(&path);
        migrate(&mut c, &MIGRATIONS[..from]).unwrap();
        c.execute("INSERT INTO devices(id,token_hash,acknowledged_cursor) VALUES('retained',zeroblob(32),0)",[]).unwrap();
        let generation: String = c
            .query_row(
                "SELECT generation FROM sync_history WHERE singleton=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let before = fs::read(&path).unwrap();
        let schema = super::schema::schema_objects(&c).unwrap();
        let mut failing = MIGRATIONS;
        failing[12].sql = Box::leak(
            format!(
                "{}\nCREATE TABLE devices(collision TEXT);",
                MIGRATIONS[12].sql
            )
            .into_boxed_str(),
        );
        assert!(
            migrate(&mut c, &failing)
                .unwrap_err()
                .contains("0013_owner_sessions_conflicts")
        );
        assert_eq!(version(&c), from as i32);
        assert_eq!(super::schema::schema_objects(&c).unwrap(), schema);
        assert_eq!(fs::read(&path).unwrap(), before);
        migrate(&mut c, &MIGRATIONS[..13]).unwrap();
        assert_eq!(version(&c), 13);
        assert_eq!(
            c.query_row(
                "SELECT generation FROM sync_history WHERE singleton=1",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            generation
        );
        assert!(
            !c.query_row("SELECT revoked FROM devices WHERE id='retained'", [], |r| r
                .get::<_, bool>(0))
                .unwrap()
        );
        assert_eq!(
            c.query_row("SELECT count(*) FROM owner_account", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}
