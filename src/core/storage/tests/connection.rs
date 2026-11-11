use super::*;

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
