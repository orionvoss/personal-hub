use super::*;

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
