use super::*;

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
