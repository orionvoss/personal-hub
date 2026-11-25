use super::*;

fn data(title: &str, parent: Option<&str>) -> Value {
    json!({"kind":"project","title":title,"description":null,"start_date":null,"end_date":null,"parent_id":parent})
}

fn links(parent: Option<&str>, primary: Option<&str>, ids: &[&str]) -> Value {
    json!({"parent_id":parent,"primary_project_id":primary,"project_ids":ids})
}

fn ok(f: &Fixture, s: &Server, h: &Path, method: &str, path: &str, body: Value) -> Value {
    let r = call(f, s, h, method, path, Some(&body));
    assert_eq!(r.status, 200, "{}", r.body);
    r.body
}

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

#[test]
fn projects_and_subtasks_preserve_single_authority_and_explicit_lifecycle_rules() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    for (id, start, end) in [
        ("root", None, None),
        ("start", Some("2026-11-10"), None),
        ("end", None, Some("2026-11-01")),
        ("child", Some("2026-01-01"), Some("2026-01-01")),
    ] {
        let mut d = data(id, if id == "child" { Some("root") } else { None });
        d["start_date"] = json!(start);
        d["end_date"] = json!(end);
        if id == "end" {
            d["kind"] = json!("period");
        }
        ok(
            &f,
            &s,
            &a,
            "POST",
            "/projects",
            json!({"request_id":id,"id":id,"base_version":0,"data":d}),
        );
    }
    let mut bad = data("dates", None);
    bad["start_date"] = json!("2026-11-02");
    bad["end_date"] = json!("2026-11-01");
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/projects",
            Some(&json!({"request_id":"bad-date","id":"bad","base_version":0,"data":bad}))
        )
        .status,
        400
    );
    for parent in ["root", "child", "missing"] {
        let r = call(
            &f,
            &s,
            &a,
            "PUT",
            "/projects/root",
            Some(
                &json!({"request_id":format!("cycle-{parent}"),"base_version":1,"data":data("root",Some(parent))}),
            ),
        );
        assert_eq!(r.status, 409);
        assert_eq!(
            r.body["error"],
            if parent == "missing" {
                "project_parent_not_found"
            } else {
                "project_cycle"
            }
        );
    }
    let plan = json!({"start_at":"2026-11-10T01:00:00.000000001Z","end_at":"2026-11-10T02:00:00.000000002Z","time_zone":"Asia/Hong_Kong"});
    let deadline = json!({"type":"date","date":"2026-12-01"});
    let task = ok(
        &f,
        &s,
        &a,
        "POST",
        "/todos",
        json!({"request_id":"task","id":"task","base_version":0,"title":"one authority","plan":plan,"deadline":deadline,"relations":links(None,Some("root"),&["end","start"])}),
    );
    ok(
        &f,
        &s,
        &a,
        "POST",
        "/todos",
        json!({"request_id":"sub","id":"sub","base_version":0,"title":"independent","relations":links(Some("task"),None,&[])}),
    );
    for id in ["root", "end", "start"] {
        let r = call(&f, &s, &a, "GET", &format!("/todos?project_id={id}"), None);
        assert_eq!(r.status, 200);
        assert_eq!(r.body["todos"], json!([task["todo"]]));
    }
    let done = ok(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/task/completion",
        json!({"request_id":"done","base_version":1,"completed":true}),
    );
    assert_eq!(done["todo"]["plan"], plan);
    assert_eq!(done["todo"]["deadline"], deadline);
    assert_eq!(
        call(&f, &s, &a, "GET", "/todos/sub", None).body["todo"]["completed"],
        false
    );
    assert_eq!(
        call(&f, &s, &a, "GET", "/todos?parent_id=task", None).body["todos"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    for (key, relation, error) in [
        ("self", links(Some("task"), None, &[]), "todo_cycle"),
        ("cycle", links(Some("sub"), None, &[]), "todo_cycle"),
        (
            "orphan",
            links(Some("missing"), None, &[]),
            "todo_parent_not_found",
        ),
        (
            "missing-project",
            links(None, Some("missing"), &[]),
            "project_not_found",
        ),
    ] {
        let r = call(
            &f,
            &s,
            &a,
            "PUT",
            "/todos/task/relations",
            Some(&json!({"request_id":key,"base_version":2,"relations":relation})),
        );
        assert_eq!(r.status, 409);
        assert_eq!(r.body["error"], error);
    }
    assert_eq!(call(&f,&s,&a,"PUT","/todos/task/relations",Some(&json!({"request_id":"duplicate","base_version":2,"relations":links(None,None,&["root","root"])}))).status,400);
    for (path, version, error) in [
        ("/projects/root", 1, "project_has_children"),
        ("/projects/start", 1, "project_has_tasks"),
        ("/todos/task", 2, "todo_has_children"),
    ] {
        let r = call(
            &f,
            &s,
            &a,
            "DELETE",
            path,
            Some(&json!({"request_id":format!("delete-{version}-{error}"),"base_version":version})),
        );
        assert_eq!(r.status, 409);
        assert_eq!(r.body["error"], error);
    }
    ok(
        &f,
        &s,
        &a,
        "PUT",
        "/projects/child",
        json!({"request_id":"move-project","base_version":1,"data":data("child",Some("end"))}),
    );
    let moved = ok(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/task/relations",
        json!({"request_id":"move","base_version":2,"relations":links(None,Some("end"),&["end"])}),
    );
    assert_eq!(moved["todo"]["plan"], plan);
    assert_eq!(moved["todo"]["deadline"], deadline);
    assert_eq!(moved["todo"]["completed"], true);
    assert!(
        call(&f, &s, &a, "GET", "/todos?project_id=root", None).body["todos"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?project_id=end&due=all&time_zone=UTC",
            None
        )
        .body["todos"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    ok(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/sub/relations",
        json!({"request_id":"detach","base_version":1,"relations":null}),
    );
    ok(
        &f,
        &s,
        &a,
        "DELETE",
        "/todos/task",
        json!({"request_id":"delete-task","base_version":3}),
    );
    assert_eq!(call(&f, &s, &a, "GET", "/todos/sub", None).status, 200);
    ok(
        &f,
        &s,
        &a,
        "DELETE",
        "/projects/root",
        json!({"request_id":"delete-root","base_version":1}),
    );
    assert_eq!(f.count("SELECT count(*) FROM todos"), 2);
    let artifact = f.directory.path().join("lifecycle-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    s.stop();
}

#[test]
fn projects_relations_conflict_sync_and_restore_preserve_candidates_and_links() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    for id in ["p", "q"] {
        ok(
            &f,
            &s,
            &a,
            "POST",
            "/projects",
            json!({"request_id":id,"id":id,"base_version":0,"data":data(id,None)}),
        );
    }
    ok(
        &f,
        &s,
        &a,
        "POST",
        "/todos",
        json!({"request_id":"task","id":"task","base_version":0,"title":"task","relations":links(None,Some("p"),&["q"])}),
    );
    let mut replica = Replica::open(&f, &s, b.clone(), "project-device");
    replica.pull(&f, &s, 1);
    let local = links(None, Some("q"), &["p"]);
    replica.queue(
        "todo",
        "task",
        "PUT",
        "/todos/task/relations",
        json!({"request_id":"offline","base_version":1,"relations":local}),
    );
    ok(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/task/title",
        json!({"request_id":"remote","base_version":1,"title":"remote title"}),
    );
    assert_eq!(replica.send(&f, &s, "offline", false), 409);
    let list = call(&f, &s, &b, "GET", "/sync/conflicts", None);
    let id = list.body["conflicts"][0]["id"].as_str().unwrap();
    let detail =
        call(&f, &s, &b, "GET", &format!("/sync/conflicts/{id}"), None).body["conflict"].clone();
    assert_eq!(detail["base"]["relations"]["primary_project_id"], "p");
    assert_eq!(detail["local"]["relations"], local);
    assert_eq!(detail["current"]["title"], "remote title");
    let command = json!({"request_id":"chosen","todo_id":"task","base_version":2,"operation":{"type":"set_organized_details","title":"chosen title","completed":false,"plan":null,"deadline":null,"relations":local}});
    ok(
        &f,
        &s,
        &b,
        "POST",
        &format!("/sync/conflicts/{id}/decision"),
        json!({"decision_id":"chosen","expected_version":2,"action":"submit","confirm":true,"command":command}),
    );
    s.stop();
    s = Server::start(&f);
    let applied = ok(
        &f,
        &s,
        &b,
        "POST",
        &format!("/sync/conflicts/{id}/apply"),
        json!({"decision_id":"chosen"}),
    );
    assert_eq!(applied["result"]["todo"]["relations"], local);
    replica.pull(&f, &s, 1);
    drop(replica);
    let replica = Replica::open(&f, &s, b.clone(), "project-device");
    assert_eq!(replica.item("todo", "task")["relations"], local);
    assert_eq!(replica.item("project", "q")["data"]["title"], "q");
    // A relation write failure must roll back authority, history, receipt and candidate.
    f.connection().execute_batch("CREATE TRIGGER fail_project_change BEFORE INSERT ON sync_changes WHEN NEW.entity_type='project' BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
    let change =
        json!({"request_id":"rollback","base_version":1,"data":data("must rollback",None)});
    assert_eq!(
        call(&f, &s, &a, "PUT", "/projects/q", Some(&change)).status,
        500
    );
    assert_eq!(
        call(&f, &s, &a, "GET", "/projects/q", None).body["project"]["version"],
        1
    );
    assert_eq!(
        f.count("SELECT count(*) FROM project_requests WHERE request_id='rollback'"),
        0
    );
    f.connection()
        .execute_batch("DROP TRIGGER fail_project_change")
        .unwrap();
    let artifact = f.directory.path().join("project-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "restored");
    let h = restored.add("restored-client");
    let mut rs = Server::start(&restored);
    assert_eq!(
        call(
            &restored,
            &rs,
            &h,
            "PUT",
            "/todos/task/relations",
            Some(&json!({"request_id":"blocked","base_version":3,"relations":null}))
        )
        .body["error"],
        "baseline_required"
    );
    let mut terminal = Terminal::new(&restored, &rs, h.clone());
    terminal.sync(&restored, &rs);
    assert_eq!(terminal.item("todo", "task")["relations"], local);
    assert_eq!(terminal.item("project", "p")["data"]["title"], "p");
    ok(
        &restored,
        &rs,
        &h,
        "PUT",
        "/todos/task/relations",
        json!({"request_id":"after-restore","base_version":3,"relations":null}),
    );
    rs.stop();
    s.stop();
    let damaged = f.directory.path().join("damaged");
    fs::create_dir(&damaged).unwrap();
    copy_artifact_files(&artifact, &damaged);
    let c = Connection::open(damaged.join("database.sqlite3")).unwrap();
    c.execute(
        "UPDATE todo_requests SET reference_sequence=0 WHERE request_id='chosen'",
        [],
    )
    .unwrap();
    c.close().unwrap();
    rehash_artifact(&damaged);
    assert!(
        !backup_command(&f, "check", &damaged, None)
            .output()
            .unwrap()
            .status
            .success()
    );
}
