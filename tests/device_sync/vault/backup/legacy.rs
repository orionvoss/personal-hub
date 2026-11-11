use super::*;

#[test]
fn schema_seventeen_backup_restores_to_vault_schema_without_rewriting_old_history() {
    let fixture = Fixture::new();
    let header = fixture.add("before-vault");
    let mut server = Server::start(&fixture);
    assert_eq!(
        push(
            &fixture,
            &server,
            &header,
            &put(
                "before-vault-write",
                "legacy-record",
                0,
                "retained before vault"
            )
        )
        .status,
        200
    );
    server.stop();
    let old = fixture.directory.path().join("schema17.sqlite3");
    schema_sixteen_copy(&fixture, &old);
    let connection = Connection::open(&old).unwrap();
    connection
        .execute_batch(include_str!(
            "../../../../migrations/0017_recurring_todos.sql"
        ))
        .unwrap();
    connection.pragma_update(None, "user_version", 17).unwrap();
    let original_history = historical_state(&connection);
    connection.close().unwrap();
    let original_bytes = fs::read(&old).unwrap();
    let artifact = fixture.directory.path().join("schema17-backup");
    backup_ok(&fixture, "create", &old, Some(&artifact));
    backup_ok(&fixture, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "schema18-restored");
    assert_eq!(restored.count("PRAGMA user_version"), 23);
    assert_eq!(restored.count("SELECT count(*) FROM vault_objects"), 0);
    assert_eq!(restored.count("SELECT count(*) FROM vault_requests"), 0);
    assert_eq!(historical_state(&restored.connection()), original_history);
    assert_eq!(fs::read(old).unwrap(), original_bytes);
    let second = restored.directory.path().join("second-backup");
    backup_ok(&restored, "create", &restored.db, Some(&second));
    backup_ok(&restored, "check", &second, None);
    println!(
        "PASS schema17 backup: source unchanged, schema18 restore has empty vault and byte-identical historical receipts"
    );
}
