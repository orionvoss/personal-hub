use super::*;

#[test]
fn version_three_upgrade_retains_all_state_and_version_four_failure_rolls_back() {
    let fixture = Fixture::new();
    seed_v2(&fixture);
    let connection = fixture.connection();
    connection
        .execute_batch(include_str!("../../../../migrations/0003_device_sync.sql"))
        .unwrap();
    connection.execute_batch("PRAGMA user_version=3; INSERT INTO devices(id,token_hash,acknowledged_cursor) VALUES('legacy',zeroblob(32),1);
        INSERT INTO sync_records VALUES('one',1,0,'fixture');
        INSERT INTO sync_changes(record_id,version,deleted,content,device_id) VALUES('one',1,0,'fixture','legacy');").unwrap();
    connection.execute("INSERT INTO sync_requests VALUES(?1,?2,?3,200,?4)", (
        "legacy", "legacy-create", put("legacy-create", "one", 0, "fixture").to_string(),
        json!({"record":{"id":"one","version":1,"deleted":false,"content":"fixture"},"sequence":1}).to_string(),
    )).unwrap();
    let before = historical_state(&connection);
    let legacy: Vec<u8> = connection
        .query_row("SELECT token_hash FROM devices", [], |row| row.get(0))
        .unwrap();
    connection.close().unwrap();
    let mut first = Server::start(&fixture);
    assert_eq!(fixture.count("PRAGMA user_version"), 22);
    assert!(historical_state(&fixture.connection()) == before);
    assert!(
        fixture
            .connection()
            .query_row("SELECT token_hash FROM devices", [], |row| row
                .get::<_, Vec<u8>>(0))
            .unwrap()
            == legacy
    );
    assert_eq!(fixture.count("SELECT acknowledged_cursor FROM devices"), 1);
    assert_eq!(fixture.count("SELECT baseline_required FROM devices"), 0);
    let generation = fixture.generation();
    first.stop();
    let mut second = Server::start(&fixture);
    assert!(fixture.generation() == generation);
    assert!(historical_state(&fixture.connection()) == before);
    second.stop();
    let failed = Fixture::new();
    seed_v2(&failed);
    failed
        .connection()
        .execute_batch(include_str!("../../../../migrations/0003_device_sync.sql"))
        .unwrap();
    failed
        .connection()
        .execute_batch(
            "PRAGMA user_version=3; ALTER TABLE devices ADD COLUMN baseline_required INTEGER;",
        )
        .unwrap();
    let bytes = fs::read(&failed.db).unwrap();
    let output = failed.command().output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("migration 0004_sync_history (version 4) failed")
    );
    assert!(
        fs::read(&failed.db).unwrap() == bytes,
        "failed migration changed the v3 database"
    );
    assert_eq!(failed.count("PRAGMA user_version"), 3);
    assert_eq!(
        failed.count("SELECT count(*) FROM sqlite_schema WHERE name='sync_history'"),
        0
    );
}
