use super::*;

#[test]
fn schema_fifteen_execution_upgrade_preserves_unknown_completion_and_old_receipts() {
    let mut f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    ok(
        &f,
        &s,
        &a,
        "POST",
        "/projects",
        json!({"request_id":"project","id":"project","base_version":0,"data":data("project",None)}),
    );
    ok(
        &f,
        &s,
        &a,
        "POST",
        "/todos",
        json!({"request_id":"old","id":"old","base_version":0,"title":"old completion","relations":links(None,Some("project"),&[])}),
    );
    let done = json!({"request_id":"old-done","base_version":1,"completed":true});
    let receipt = ok(&f, &s, &a, "PUT", "/todos/old/completion", done.clone());
    s.stop();
    let old = f.directory.path().join("schema15.sqlite3");
    schema_fifteen_copy(&f, &old);
    f.db = old;
    let before = f.rows(
        "SELECT json_array(request_json,response_json) FROM todo_requests ORDER BY request_id",
    );
    let generation = f.generation();
    let artifact = f.directory.path().join("schema15-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 23);
    assert_eq!(f.generation(), generation);
    assert_eq!(
        f.rows(
            "SELECT json_array(request_json,response_json) FROM todo_requests ORDER BY request_id"
        ),
        before
    );
    assert_eq!(
        ok(&f, &s, &a, "PUT", "/todos/old/completion", done),
        receipt
    );
    assert!(receipt["todo"].get("completed_at").is_none());
    assert!(receipt["todo"].get("extra_plans").is_none());
    let restored = restore_fixture(&artifact, "schema15-restored");
    assert_eq!(restored.count("PRAGMA user_version"), 23);
    s.stop();
}
