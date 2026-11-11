use super::*;

#[test]
fn schema_fourteen_tasks_upgrade_without_rewriting_history_or_receipts() {
    let mut f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let original = json!({"request_id":"old","id":"old","base_version":0,"title":"old independent","deadline":{"type":"date","date":"2026-11-30"}});
    let receipt = ok(&f, &s, &a, "POST", "/todos", original.clone());
    s.stop();
    let legacy = f.directory.path().join("schema14.sqlite3");
    schema_fourteen_copy(&f, &legacy);
    f.db = legacy;
    let before = f.rows("SELECT json_array(request_json,response_json) FROM todo_requests");
    let artifact = f.directory.path().join("old-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let bytes = artifact_bytes(&artifact);
    s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 22);
    assert_eq!(
        f.rows("SELECT json_array(request_json,response_json) FROM todo_requests"),
        before
    );
    assert_eq!(ok(&f, &s, &a, "POST", "/todos", original), receipt);
    assert!(
        call(&f, &s, &a, "GET", "/todos/old", None).body["todo"]
            .get("relations")
            .is_none()
    );
    ok(
        &f,
        &s,
        &a,
        "POST",
        "/projects",
        json!({"request_id":"new","id":"new","base_version":0,"data":data("new",None)}),
    );
    let organized = ok(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/old/relations",
        json!({"request_id":"organize","base_version":1,"relations":links(None,Some("new"),&[])}),
    );
    assert_eq!(organized["todo"]["deadline"], receipt["todo"]["deadline"]);
    let restore = restore_fixture(&artifact, "old-restored");
    assert_eq!(restore.count("PRAGMA user_version"), 22);
    assert_eq!(artifact_bytes(&artifact), bytes);
    s.stop();
}
