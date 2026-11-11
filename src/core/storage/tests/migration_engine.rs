use super::*;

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
