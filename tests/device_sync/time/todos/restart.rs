use super::*;

#[test]
fn todo_normal_process_restart_keeps_revocations_tombstones_cached_conflicts_and_ack() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let c = f.add("C");
    let mut first = Server::start(&f);
    let initial = create("cached", "one", "normal restart");
    assert_eq!(post(&f, &first, &c, &initial).status, 200);
    assert_eq!(
        post(&f, &first, &b, &create("other", "other", "unaffected")).status,
        200
    );
    let done = completed("complete", 1, true);
    let success = complete(&f, &first, &a, "one", &done);
    assert_eq!(success.status, 200);
    let stale = title("stale", 1, "not committed");
    let conflict = edit(&f, &first, &b, "one", &stale);
    assert_eq!(conflict.status, 409);
    let deletion = remove("delete", 2);
    let deleted = drop_todo(&f, &first, &a, "one", &deletion);
    assert_eq!(deleted.status, 200);
    assert!(f.admin(&["device", "revoke", "C"]).status.success());
    let mut ca = Terminal::new(&f, &first, a.clone());
    ca.sync(&f, &first);
    let state = f.snapshot();
    let generation = f.generation();
    let pid = first.pid;
    first.stop();
    let mut second = Server::start(&f);
    assert_ne!(pid, second.pid);
    assert!(f.snapshot() == state && f.generation() == generation);
    assert_eq!(post(&f, &second, &c, &initial).status, 401);
    assert_eq!(call(&f, &second, &c, "GET", "/todos", None).status, 401);
    assert!(complete(&f, &second, &a, "one", &done).body == success.body);
    assert!(edit(&f, &second, &b, "one", &stale).body == conflict.body);
    assert!(drop_todo(&f, &second, &a, "one", &deletion).body == deleted.body);
    assert_eq!(
        call(&f, &second, &a, "GET", "/devices/me", None).body["acknowledged_cursor"],
        4
    );
    assert_eq!(call(&f, &second, &a, "GET", "/todos/one", None).status, 404);
    assert_eq!(
        post(&f, &second, &b, &create("recreate", "one", "old ID")).body["error"],
        "todo_deleted"
    );
    let mut cb = Terminal::new(&f, &second, b.clone());
    cb.sync(&f, &second);
    assert!(cb.state == ca.state);
    assert_eq!(cb.item("todo", "one")["version"], 3);
    assert_eq!(cb.item("todo", "one")["deleted"], true);
    second.stop();
    f.assert_no_credentials_in_logs(&second.log, &[&a, &b, &c]);
    println!(
        "PASS todo restart: unchanged generation; revoked cache denied; tombstone, successful/conflicting receipts and cursor retained across PID {pid} -> {}",
        second.pid
    );
}
