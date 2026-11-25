use super::*;

fn ok(f: &Fixture, s: &Server, h: &Path, method: &str, path: &str, body: Value) -> Value {
    let response = call(f, s, h, method, path, Some(&body));
    assert_eq!(response.status, 200, "{}", response.body);
    response.body
}

fn data(title: &str) -> Value {
    json!({"start_date":"2026-11-10","rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":10}},
        "title":title,"relations":{"parent_id":"parent","primary_project_id":"project","project_ids":[]},"ended_on":null})
}

fn materialize(
    f: &Fixture,
    s: &Server,
    a: &Path,
    key: &str,
    version: i64,
    day: &str,
    action: &str,
) -> Value {
    ok(
        f,
        s,
        a,
        "POST",
        &format!("/todo-series/series/occurrences/{day}/materialize"),
        json!({"request_id":key,"series_version":version,"action":action,"completed_at":if action=="complete" {Some("2026-11-11T03:00:00Z")}else{None}}),
    )
}

#[test]
fn recurring_todos_preserve_independent_history_sync_and_verified_restore() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    ok(
        &f,
        &s,
        &a,
        "POST",
        "/projects",
        json!({"request_id":"project","id":"project","base_version":0,
        "data":{"kind":"project","title":"project","description":null,"start_date":null,"end_date":null,"parent_id":null}}),
    );
    ok(
        &f,
        &s,
        &a,
        "POST",
        "/todos",
        json!({"request_id":"parent","id":"parent","base_version":0,"title":"independent parent"}),
    );
    let created = ok(
        &f,
        &s,
        &a,
        "POST",
        "/todo-series",
        json!({"request_id":"series","id":"series","base_version":0,"data":data("original template")}),
    );
    let before = f.count("SELECT count(*) FROM sync_changes");
    let preview = call(
        &f,
        &s,
        &a,
        "GET",
        "/todo-series/occurrences?start_date=2026-11-10&end_date=2026-11-14",
        None,
    );
    assert_eq!(preview.status, 200, "{}", preview.body);
    assert_eq!(preview.body["occurrences"].as_array().unwrap().len(), 4);
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), before);
    assert_eq!(f.count("SELECT count(*) FROM todos"), 1);
    for path in ["/projects/project", "/todos/parent"] {
        assert_eq!(call(&f,&s,&a,"DELETE",path,Some(&json!({"request_id":format!("blocked-{}",if path.starts_with("/projects") {"project"}else{"parent"}),"base_version":1}))).status,409);
    }
    let opened = materialize(&f, &s, &a, "open", 1, "2026-11-10", "open");
    let open_id = opened["todo"]["id"].as_str().unwrap();
    let high = f.count("SELECT max(sequence) FROM sync_changes");
    let again = materialize(&f, &s, &b, "open-again", 1, "2026-11-10", "open");
    assert_eq!(
        again,
        json!({"todo":opened["todo"],"sequence":null,"existing":true})
    );
    assert_eq!(f.count("SELECT max(sequence) FROM sync_changes"), high);
    let already = call(
        &f,
        &s,
        &b,
        "POST",
        "/todo-series/series/occurrences/2026-11-10/materialize",
        Some(&json!({"request_id":"already","series_version":1,"action":"skip"})),
    );
    assert_eq!(already.status, 409);
    assert_eq!(already.body["error"], "occurrence_already_materialized");
    assert_eq!(already.body["todo"], opened["todo"]);
    let completed = materialize(&f, &s, &a, "complete", 1, "2026-11-11", "complete");
    let skipped = materialize(&f, &s, &a, "skip", 1, "2026-11-12", "skip");
    assert_eq!(
        completed["todo"]["completed_at"],
        "2026-11-11T03:00:00.000000000Z"
    );
    assert_eq!(skipped["todo"]["skipped"], true);
    assert_eq!(
        call(&f, &s, &a, "GET", "/todo-series/series", None).body["todo_series"],
        created["todo_series"]
    );
    let mut changed_rule = data("bad rule");
    changed_rule["rule"]["interval"] = json!(2);
    let locked = call(
        &f,
        &s,
        &a,
        "PUT",
        "/todo-series/series",
        Some(&json!({"request_id":"locked","base_version":1,"data":changed_rule})),
    );
    assert_eq!(locked.status, 409);
    assert_eq!(locked.body["error"], "todo_series_rule_locked");
    ok(
        &f,
        &s,
        &a,
        "PUT",
        "/todo-series/series",
        json!({"request_id":"template","base_version":1,"data":data("new template")}),
    );
    let future = materialize(&f, &s, &a, "future", 2, "2026-11-13", "open");
    assert_eq!(future["todo"]["title"], "new template");
    assert_eq!(future["todo"]["source"]["series_version"], 2);
    assert_eq!(
        call(&f, &s, &a, "GET", &format!("/todos/{open_id}"), None).body["todo"],
        opened["todo"]
    );
    let plan = json!({"start_at":"2026-11-20T01:00:00.000000000Z","end_at":"2026-11-20T02:00:00.000000000Z","time_zone":"UTC"});
    let edited = ok(
        &f,
        &s,
        &a,
        "PUT",
        &format!("/todos/{open_id}/plan"),
        json!({"request_id":"move-once","base_version":1,"plan":plan}),
    );
    assert_eq!(edited["todo"]["source"], opened["todo"]["source"]);
    assert_eq!(edited["todo"]["deadline"], opened["todo"]["deadline"]);
    let paused = ok(
        &f,
        &s,
        &a,
        "PUT",
        &format!("/todos/{open_id}/skip"),
        json!({"request_id":"skip-opened","base_version":2,"skipped":true}),
    );
    assert_eq!(paused["todo"]["skipped"], true);
    let edited = ok(
        &f,
        &s,
        &a,
        "PUT",
        &format!("/todos/{open_id}/skip"),
        json!({"request_id":"reopen","base_version":3,"skipped":false}),
    );
    assert_eq!(edited["todo"]["plan"], plan);
    assert_eq!(edited["todo"]["source"], opened["todo"]["source"]);
    let skip_id = skipped["todo"]["id"].as_str().unwrap();
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            &format!("/todos/{skip_id}/completion"),
            Some(&json!({"request_id":"skip-cannot-complete","base_version":1,"completed":true}))
        )
        .body["error"],
        "todo_skipped"
    );
    let deleted = ok(
        &f,
        &s,
        &a,
        "DELETE",
        &format!("/todos/{skip_id}"),
        json!({"request_id":"delete-instance","base_version":1}),
    );
    assert_eq!(deleted["todo"]["source"], skipped["todo"]["source"]);
    assert!(deleted["todo"].get("skipped").is_none());
    ok(
        &f,
        &s,
        &a,
        "POST",
        "/todo-series/series/end",
        json!({"request_id":"end","base_version":2,"date":"2026-11-11"}),
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            &format!("/todos/{}", future["todo"]["id"].as_str().unwrap()),
            None
        )
        .body["todo"],
        future["todo"]
    );
    let ended = call(
        &f,
        &s,
        &a,
        "POST",
        "/todo-series/series/occurrences/2026-11-14/materialize",
        Some(&json!({"request_id":"after-end","series_version":3,"action":"open"})),
    );
    assert_eq!(ended.status, 409);
    assert_eq!(ended.body["error"], "todo_occurrence_not_found");
    let cancelled = ok(
        &f,
        &s,
        &a,
        "DELETE",
        "/todo-series/series",
        json!({"request_id":"delete-series","base_version":3}),
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            &format!("/todos/{}", completed["todo"]["id"].as_str().unwrap()),
            None
        )
        .body["todo"],
        completed["todo"]
    );
    let mut terminal = Terminal::new(&f, &s, b.clone());
    terminal.sync(&f, &s);
    assert_eq!(terminal.item("todo", open_id), &edited["todo"]);
    assert_eq!(terminal.item("todo", skip_id), &deleted["todo"]);
    assert_eq!(
        terminal.item("todo_series", "series"),
        &cancelled["todo_series"]
    );

    ok(
        &f,
        &s,
        &a,
        "POST",
        "/todo-series",
        json!({"request_id":"c-series","id":"c-series","base_version":0,
        "data":{"start_date":"2026-11-10","rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":2}},"title":"original template","relations":null,"ended_on":null}}),
    );
    let c_path = "/todo-series/c-series/occurrences/2026-11-10/materialize";
    let c_opened = ok(
        &f,
        &s,
        &b,
        "POST",
        c_path,
        json!({"request_id":"c-open","series_version":1,"action":"open"}),
    );
    let cid = c_opened["todo"]["id"].as_str().unwrap();
    let remote = ok(
        &f,
        &s,
        &b,
        "PUT",
        &format!("/todos/{cid}/title"),
        json!({"request_id":"c-remote-first","base_version":1,"title":"remote at conflict"}),
    );
    let refused = call(
        &f,
        &s,
        &a,
        "POST",
        c_path,
        Some(
            &json!({"request_id":"c-complete-old","series_version":1,"action":"complete","completed_at":"2026-11-10T03:00:00Z"}),
        ),
    );
    assert_eq!(refused.status, 409);
    assert_eq!(refused.body["error"], "occurrence_already_materialized");
    let conflicts = call(&f, &s, &a, "GET", "/sync/conflicts", None);
    let conflict_id = conflicts.body["conflicts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["entity_id"] == "c-series")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    ok(
        &f,
        &s,
        &b,
        "PUT",
        &format!("/todos/{cid}/title"),
        json!({"request_id":"c-remote-later","base_version":2,"title":"newer remote title"}),
    );
    let current = ok(
        &f,
        &s,
        &b,
        "PUT",
        &format!("/todos/{cid}/skip"),
        json!({"request_id":"c-remote-skip","base_version":3,"skipped":true}),
    );
    let c_high = f.count("SELECT max(sequence) FROM sync_changes");
    let detail = call(
        &f,
        &s,
        &a,
        "GET",
        &format!("/sync/conflicts/{conflict_id}"),
        None,
    );
    assert_eq!(detail.status, 200);
    let review = &detail.body["conflict"];
    assert_eq!(review["occurrence_remote"], remote["todo"]);
    assert_eq!(review["occurrence_current"], current["todo"]);
    assert_eq!(review["occurrence_local"]["id"], cid);
    assert_eq!(review["occurrence_local"]["title"], "original template");
    assert_eq!(review["occurrence_local"]["completed"], true);
    assert_eq!(
        review["occurrence_local"]["completed_at"],
        "2026-11-10T03:00:00.000000000Z"
    );
    assert_eq!(
        review["occurrence_local"]["source"],
        c_opened["todo"]["source"]
    );
    assert_eq!(review["current"]["id"], "c-series");
    assert_eq!(review["current"]["version"], 1);
    assert_eq!(f.count("SELECT max(sequence) FROM sync_changes"), c_high);
    let actual_id = review["occurrence_current"]["id"].as_str().unwrap();
    let actual = call(&f, &s, &a, "GET", &format!("/todos/{actual_id}"), None);
    assert_eq!(actual.body["todo"], current["todo"]);
    let edited_c = ok(
        &f,
        &s,
        &a,
        "PUT",
        &format!("/todos/{actual_id}/title"),
        json!({"request_id":"c-edit-actual","base_version":4,"title":"explicit actual edit"}),
    );
    assert_eq!(edited_c["todo"]["source"], c_opened["todo"]["source"]);
    assert_eq!(edited_c["todo"]["skipped"], true);
    let after = call(
        &f,
        &s,
        &a,
        "GET",
        &format!("/sync/conflicts/{conflict_id}"),
        None,
    );
    assert_eq!(after.body["conflict"]["occurrence_remote"], remote["todo"]);
    assert_eq!(
        after.body["conflict"]["occurrence_current"],
        edited_c["todo"]
    );
    assert_eq!(
        after.body["conflict"]["occurrence_local"],
        review["occurrence_local"]
    );
    terminal.sync(&f, &s);

    let artifact = f.directory.path().join("recurring-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "recurring-restored");
    let restored_header = restored.add("restored");
    let mut rs = Server::start(&restored);
    let mut restored_terminal = Terminal::new(&restored, &rs, restored_header);
    restored_terminal.sync(&restored, &rs);
    assert_eq!(restored_terminal.state, terminal.state);
    rs.stop();
    s.stop();

    // Rehashing cannot legitimize a fabricated historical source version or
    // a false no-op receipt: validation replays the original shared timeline.
    assert_corruptions_rejected(
        &f,
        &artifact,
        &[
            (
                "wrong-source-version",
                "UPDATE todos SET source=replace(source,'\"series_version\":1','\"series_version\":2') WHERE source IS NOT NULL;
                 UPDATE sync_changes SET todo_source=replace(todo_source,'\"series_version\":1','\"series_version\":2') WHERE todo_source IS NOT NULL;
                 UPDATE todo_series_requests SET response_json=replace(response_json,'\"series_version\":1','\"series_version\":2');
                 UPDATE todo_requests SET response_json=replace(response_json,'\"series_version\":1','\"series_version\":2');",
            ),
            (
                "fabricated-existing",
                "UPDATE todo_series_requests SET reference_sequence=0 WHERE request_id='open-again';",
            ),
        ],
    );
}
