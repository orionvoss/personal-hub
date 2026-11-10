//! Multi-slot execution, explicit completion time and retained reconciliation.
use super::*;

fn slot(hour: &str) -> Value {
    json!({"start_at":format!("2026-11-10T{hour}:00:00.123456789Z"),"end_at":format!("2026-11-10T{hour}:30:00.987654321Z"),"time_zone":"UTC"})
}
fn details(key: &str, version: i64) -> Value {
    json!({"request_id":key,"base_version":version,"title":"one task","plan":slot("09"),"extra_plans":[slot("13")],"deadline":{"type":"date","date":"2026-11-12"},"completed":false,"completed_at":null,"relations":null})
}
fn accepted(f: &Fixture, s: &Server, h: &Path, method: &str, path: &str, body: &Value) -> Value {
    let response = call(f, s, h, method, path, Some(body));
    assert_eq!(response.status, 200, "{}", response.body);
    response.body
}

#[test]
fn execution_http_keeps_one_authority_and_validates_complete_atomic_details() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let mut request = details("create", 0);
    request["id"] = json!("task");
    let created = accepted(&f, &s, &a, "POST", "/todos", &request);
    assert_eq!(created["todo"]["extra_plans"], json!([slot("13")]));
    assert!(created["todo"].get("completed_at").is_none());
    assert_eq!(accepted(&f, &s, &a, "POST", "/todos", &request), created);
    let calendar = crate::support::calendar_range(&f, &s, &a, "2026-11-10", "2026-11-11", "UTC");
    assert_eq!(calendar.status, 200);
    let projections = calendar.body["todo_plans"].as_array().unwrap();
    assert_eq!(projections.len(), 2);
    for (index, projection) in projections.iter().enumerate() {
        assert_eq!(projection["id"], "task");
        assert_eq!(projection["version"], 1);
        assert_eq!(projection["plan_index"], index);
        assert_eq!(
            projection["execution_plan"],
            slot(if index == 0 { "09" } else { "13" })
        );
        let mut authority = projection.clone();
        authority.as_object_mut().unwrap().remove("plan_index");
        authority.as_object_mut().unwrap().remove("execution_plan");
        assert_eq!(authority, created["todo"]);
    }
    assert_eq!(f.count("SELECT count(*) FROM todos"), 1);
    assert_eq!(f.count("SELECT count(*) FROM events"), 0);
    for field in ["extra_plans", "completed_at"] {
        let mut missing = details("missing", 1);
        missing.as_object_mut().unwrap().remove(field);
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "PUT",
                "/todos/task/scheduled-details",
                Some(&missing)
            )
            .status,
            400
        );
    }
    for (field, value, code) in [
        ("plan", Value::Null, "invalid_todo_plans"),
        (
            "completed_at",
            json!("2026-11-10T14:00:00Z"),
            "invalid_completion_time",
        ),
        (
            "extra_plans",
            json!(vec![slot("13"); 32]),
            "invalid_todo_plans",
        ),
    ] {
        let mut invalid = details("invalid", 1);
        invalid[field] = value;
        let response = call(
            &f,
            &s,
            &a,
            "PUT",
            "/todos/task/scheduled-details",
            Some(&invalid),
        );
        assert_eq!(response.status, 400);
        assert_eq!(response.body["error"], code);
    }
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 1);
    assert_eq!(f.count("SELECT count(*) FROM todo_requests"), 1);
    let renamed = accepted(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/task/title",
        &title("rename", 1, "renamed"),
    );
    assert_eq!(
        renamed["todo"]["extra_plans"],
        created["todo"]["extra_plans"]
    );
    let mut complete = details("done", 2);
    complete["completed"] = json!(true);
    complete["completed_at"] = json!("2026-11-10T22:04:05.123456789+08:00");
    let completed = accepted(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/task/scheduled-details",
        &complete,
    );
    assert_eq!(
        completed["todo"]["completed_at"],
        "2026-11-10T14:04:05.123456789Z"
    );
    assert_eq!(completed["todo"]["plan"], slot("09"));
    assert_eq!(completed["todo"]["deadline"], created["todo"]["deadline"]);
    let legacy = accepted(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/task",
        &json!({"request_id":"legacy","base_version":3,"title":"legacy title","completed":true,"deadline":null}),
    );
    assert_eq!(
        legacy["todo"]["completed_at"],
        completed["todo"]["completed_at"]
    );
    assert_eq!(
        legacy["todo"]["extra_plans"],
        completed["todo"]["extra_plans"]
    );
    let reopened = accepted(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/task/completion",
        &json!({"request_id":"reopen","base_version":4,"completed":false}),
    );
    assert!(reopened["todo"].get("completed_at").is_none());
    assert_eq!(
        reopened["todo"]["extra_plans"],
        created["todo"]["extra_plans"]
    );
    let cleared = accepted(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/task/plan",
        &json!({"request_id":"clear","base_version":5,"plan":null}),
    );
    assert!(cleared["todo"].get("plan").is_none() && cleared["todo"].get("extra_plans").is_none());
    f.connection().execute_batch("CREATE TRIGGER execution_failure BEFORE INSERT ON sync_changes WHEN NEW.entity_type='todo' BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
    let retry = details("rollback", 6);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/todos/task/scheduled-details",
            Some(&retry)
        )
        .status,
        500
    );
    assert_eq!(
        call(&f, &s, &a, "GET", "/todos/task", None).body["todo"],
        cleared["todo"]
    );
    assert_eq!(
        f.count("SELECT count(*) FROM todo_requests WHERE request_id='rollback'"),
        0
    );
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 6);
    f.connection()
        .execute_batch("DROP TRIGGER execution_failure")
        .unwrap();
    accepted(&f, &s, &a, "PUT", "/todos/task/scheduled-details", &retry);
    let backup = f.directory.path().join("execution-lifecycle");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    s.stop();
}

#[test]
fn execution_conflicts_sync_and_restore_keep_base_candidates_slots_and_completion_time() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    accepted(
        &f,
        &s,
        &a,
        "POST",
        "/projects",
        &json!({"request_id":"p","id":"p","base_version":0,"data":{"kind":"project","title":"project","description":null,"start_date":null,"end_date":null,"parent_id":null}}),
    );
    let mut original = details("create", 0);
    original["id"] = json!("task");
    original["completed"] = json!(true);
    original["completed_at"] = json!("2026-11-10T14:00:00.000000000Z");
    original["relations"] = json!({"parent_id":null,"primary_project_id":"p","project_ids":[]});
    let created = accepted(&f, &s, &a, "POST", "/todos", &original);
    let mut replica = Replica::open(&f, &s, b.clone(), "execution-client");
    replica.pull(&f, &s, 1);
    let mut local = details("offline", 1);
    local["title"] = json!("local choice");
    local["extra_plans"] = json!([slot("15")]);
    local["completed"] = json!(true);
    local["completed_at"] = json!("2026-11-10T16:00:00.000000001Z");
    local["relations"] = original["relations"].clone();
    replica.queue(
        "todo",
        "task",
        "PUT",
        "/todos/task/scheduled-details",
        local.clone(),
    );
    let remote = accepted(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/task/title",
        &title("remote", 1, "remote choice"),
    );
    assert_eq!(replica.send(&f, &s, "offline", false), 409);
    let conflicts = call(&f, &s, &b, "GET", "/sync/conflicts", None);
    let id = conflicts.body["conflicts"][0]["id"].as_str().unwrap();
    let detail =
        call(&f, &s, &b, "GET", &format!("/sync/conflicts/{id}"), None).body["conflict"].clone();
    assert_eq!(detail["base"], created["todo"]);
    assert_eq!(detail["local"]["extra_plans"], local["extra_plans"]);
    assert_eq!(detail["local"]["completed_at"], local["completed_at"]);
    assert_eq!(detail["current"], remote["todo"]);
    assert_eq!(
        detail["current"]["extra_plans"],
        created["todo"]["extra_plans"]
    );
    let mut operation = local.clone();
    operation.as_object_mut().unwrap().remove("request_id");
    operation.as_object_mut().unwrap().remove("base_version");
    operation["type"] = json!("set_scheduled_details");
    let command = json!({"request_id":"choose-local","todo_id":"task","base_version":2,"operation":operation});
    accepted(
        &f,
        &s,
        &b,
        "POST",
        &format!("/sync/conflicts/{id}/decision"),
        &json!({"decision_id":"choose-local","expected_version":2,"action":"submit","confirm":true,"command":command}),
    );
    s.stop();
    s = Server::start(&f);
    let applied = accepted(
        &f,
        &s,
        &b,
        "POST",
        &format!("/sync/conflicts/{id}/apply"),
        &json!({"decision_id":"choose-local"}),
    );
    let expected = applied["result"]["todo"].clone();
    assert_eq!(expected["extra_plans"], local["extra_plans"]);
    assert_eq!(expected["completed_at"], local["completed_at"]);
    replica.pull(&f, &s, 1);
    assert_eq!(replica.item("todo", "task"), &expected);
    drop(replica);
    assert_eq!(
        Replica::open(&f, &s, b, "execution-client").item("todo", "task"),
        &expected
    );
    let artifact = f.directory.path().join("execution-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "execution-restored");
    let h = restored.add("restored-client");
    let mut rs = Server::start(&restored);
    let mut terminal = Terminal::new(&restored, &rs, h.clone());
    terminal.sync(&restored, &rs);
    assert_eq!(terminal.item("todo", "task"), &expected);
    assert_eq!(terminal.item("project", "p")["data"]["title"], "project");
    assert_eq!(
        call(&restored, &rs, &h, "GET", "/todos/task", None).body["todo"],
        expected
    );
    let mut change = local;
    change["request_id"] = json!("after-restore");
    change["base_version"] = json!(3);
    accepted(
        &restored,
        &rs,
        &h,
        "PUT",
        "/todos/task/scheduled-details",
        &change,
    );
    rs.stop();
    s.stop();
}
