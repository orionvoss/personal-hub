use super::*;

#[test]
fn calendar_schema_nine_readonly_upgrade_preserves_old_receipts_and_rejects_new_operation() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    series(&f, &s, &a, "one", 2);
    let cancel = op("old-cancel", 1);
    let success = call(
        &f,
        &s,
        &a,
        "DELETE",
        "/event-series/one/instances/0",
        Some(&cancel),
    );
    let stale = op("old-stale", 1);
    let conflict = call(
        &f,
        &s,
        &a,
        "DELETE",
        "/event-series/one/instances/1",
        Some(&stale),
    );
    s.stop();
    pre_finance_schema(&f, 9);
    let artifact = f.directory.path().join("schema-nine");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let bytes = artifact_bytes(&artifact);
    backup_ok(&f, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "restored");
    assert_eq!(restored.count("PRAGMA user_version"), 21);
    assert!(artifact_bytes(&artifact) == bytes);
    let mut next = Server::start(&f);
    f.reauthorize_mock(&a);
    assert_eq!(f.count("PRAGMA user_version"), 21);
    assert!(
        call(
            &f,
            &next,
            &a,
            "DELETE",
            "/event-series/one/instances/0",
            Some(&cancel)
        )
        .body
            == success.body
    );
    assert!(
        call(
            &f,
            &next,
            &a,
            "DELETE",
            "/event-series/one/instances/1",
            Some(&stale)
        )
        .body
            == conflict.body
    );
    assert_eq!(
        restore(&f, &next, &a, "one", 0, &op("new-restore", 2)).status,
        200
    );
    next.stop();
    let current = f.directory.path().join("current");
    backup_ok(&f, "create", &f.db, Some(&current));
    let c = Connection::open(current.join("database.sqlite3")).unwrap();
    c.pragma_update(None, "user_version", 9).unwrap();
    c.close().unwrap();
    rehash_artifact(&current);
    let manifest = current.join("manifest.json");
    let mut m: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    m["schema_version"] = json!(9);
    fs::write(&manifest, m.to_string()).unwrap();
    assert!(
        !backup_command(&f, "check", &current, None)
            .output()
            .unwrap()
            .status
            .success()
    );
}
