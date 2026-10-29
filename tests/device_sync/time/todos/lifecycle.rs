use super::*;

#[test]
fn two_terminals_use_formal_todos_filters_explicit_targets_and_typed_shared_history() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(f.count("SELECT count(*) FROM todos"), 0);
    let mut ca = Terminal::new(&f, &s, a.clone());
    let mut cb = Terminal::new(&f, &s, b.clone());
    let initial = post(
        &f,
        &s,
        &a,
        &create("shared", "one", "模拟 Unicode 🦀 'title'\nsecond line"),
    );
    assert_eq!(initial.status, 200);
    assert_eq!(initial.body["todo"]["completed"], false);
    assert_eq!(initial.body["todo"]["version"], 1);
    cb.sync(&f, &s);
    assert!(cb.item("todo", "one") == &initial.body["todo"]);
    assert_eq!(
        post(&f, &s, &a, &create("other", "aaa", "independent")).status,
        200
    );
    // Same record ID and same request key belong to a separate legacy namespace.
    assert_eq!(
        push(&f, &s, &a, &put("shared", "one", 0, "legacy fixture")).status,
        200
    );
    assert_eq!(call(&f, &s, &b, "GET", "/todos/one", None).status, 200);
    assert_eq!(
        edit(&f, &s, &b, "one", &title("title", 1, "changed by B")).status,
        200
    );
    let target = completed("complete", 2, true);
    let done = complete(&f, &s, &b, "one", &target);
    assert_eq!(done.status, 200);
    let before = f.snapshot();
    assert!(complete(&f, &s, &b, "one", &target).body == done.body);
    assert!(f.snapshot() == before);
    ca.sync(&f, &s);
    assert_eq!(ca.item("todo", "one")["completed"], true);
    assert_eq!(ca.item("todo", "one")["version"], 3);
    assert_eq!(ca.item("record", "one")["version"], 1);
    let all = call(&f, &s, &a, "GET", "/todos?status=all", None);
    let ids: Vec<_> = all.body["todos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["aaa", "one"]);
    assert_eq!(
        call(&f, &s, &a, "GET", "/todos?status=completed", None).body["todos"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        call(&f, &s, &a, "GET", "/todos?status=incomplete", None).body["todos"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // A new key setting the same target still advances exactly once.
    let same = complete(&f, &s, &a, "one", &completed("same-state", 3, true));
    assert_eq!(same.status, 200);
    assert_eq!(same.body["todo"]["version"], 4);
    assert_eq!(same.body["todo"]["completed"], true);
    let undo = completed("undo", 4, false);
    let undone = complete(&f, &s, &a, "one", &undo);
    assert_eq!(undone.status, 200);
    assert!(complete(&f, &s, &a, "one", &undo).body == undone.body);
    cb.sync(&f, &s);
    assert_eq!(cb.item("todo", "one")["completed"], false);
    assert_eq!(cb.item("todo", "one")["version"], 5);
    let gone = drop_todo(&f, &s, &b, "one", &remove("delete", 5));
    assert_eq!(gone.status, 200);
    ca.sync(&f, &s);
    assert_eq!(ca.item("todo", "one")["deleted"], true);
    assert_eq!(ca.item("todo", "one")["title"], Value::Null);
    assert_eq!(call(&f, &s, &a, "GET", "/todos/one", None).status, 404);
    assert_eq!(
        call(&f, &s, &a, "GET", "/todos", None).body["todos"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    for (method, path, body) in [
        (
            "POST",
            "/todos",
            create("recreate", "one", "no resurrection"),
        ),
        (
            "PUT",
            "/todos/one/title",
            title("old", 1, "old offline state"),
        ),
        (
            "PUT",
            "/todos/one/completion",
            completed("latest", 6, false),
        ),
        ("DELETE", "/todos/one", remove("again", 6)),
    ] {
        let response = call(&f, &s, &a, method, path, Some(&body));
        assert_eq!(response.status, 409);
        assert_eq!(response.body["error"], "todo_deleted");
    }
    assert_eq!(f.count("SELECT version FROM todos WHERE id='one'"), 6);
    // Generic put/delete cannot touch the todo even with matching IDs.
    assert_eq!(
        push(&f, &s, &a, &put("legacy-edit", "one", 1, "arbitrary text")).status,
        200
    );
    assert_eq!(f.count("SELECT version FROM todos WHERE id='one'"), 6);
    assert_eq!(
        call(&f, &s, &a, "GET", "/todos/aaa", None).body["todo"]["version"],
        1
    );
    let backup = f.directory.path().join("checked-todos");
    backup_ok(&f, "create", &f.db, Some(&backup));
    s.stop();
    f.assert_no_credentials_in_logs(&s.log, &[&a, &b]);
    let log = fs::read_to_string(&s.log).unwrap();
    assert!(
        !log.contains("changed by B") && !log.contains("模拟 Unicode"),
        "todo text leaked to logs"
    );
}
