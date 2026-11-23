use super::*;

#[test]
fn schema_fifteen_tasks_upgrade_without_rewriting_history_or_receipts() {
    let mut f15 = Fixture::new();
    let a15 = f15.add("A");
    let mut s15 = Server::start(&f15);
    ok(
        &f15,
        &s15,
        &a15,
        "POST",
        "/projects",
        json!({"request_id":"project","id":"project","base_version":0,"data":data("project",None)}),
    );
    ok(
        &f15,
        &s15,
        &a15,
        "POST",
        "/todos",
        json!({"request_id":"old","id":"old","base_version":0,"title":"old completion","relations":links(None,Some("project"),&[])}),
    );
    let done = json!({"request_id":"old-done","base_version":1,"completed":true});
    let receipt15 = ok(
        &f15,
        &s15,
        &a15,
        "PUT",
        "/todos/old/completion",
        done.clone(),
    );
    s15.stop();
    let old15 = f15.directory.path().join("schema15.sqlite3");
    schema_fifteen_copy(&f15, &old15);
    f15.db = old15;
    let before15 = f15.rows(
        "SELECT json_array(request_json,response_json) FROM todo_requests ORDER BY request_id",
    );
    let generation15 = f15.generation();
    let artifact15 = f15.directory.path().join("schema15-backup");
    backup_ok(&f15, "create", &f15.db, Some(&artifact15));
    s15 = Server::start(&f15);
    assert_eq!(f15.count("PRAGMA user_version"), SCHEMA_VERSION);
    assert_eq!(f15.generation(), generation15);
    assert_eq!(
        f15.rows(
            "SELECT json_array(request_json,response_json) FROM todo_requests ORDER BY request_id"
        ),
        before15
    );
    assert_eq!(
        ok(&f15, &s15, &a15, "PUT", "/todos/old/completion", done),
        receipt15
    );
    assert!(receipt15["todo"].get("completed_at").is_none());
    assert!(receipt15["todo"].get("extra_plans").is_none());
    let restored15 = restore_fixture(&artifact15, "schema15-restored");
    assert_eq!(restored15.count("PRAGMA user_version"), SCHEMA_VERSION);
    s15.stop();
}
