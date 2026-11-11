use super::*;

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
