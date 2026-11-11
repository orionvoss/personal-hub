use super::*;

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
