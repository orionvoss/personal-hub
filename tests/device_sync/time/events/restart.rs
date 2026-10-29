use super::*;

#[test]
fn calendar_actual_new_pid_retains_generation_deletes_success_conflict_revocation_and_ack() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let c = f.add("C");
    let mut s = Server::start(&f);
    let initial = create("first", "one", standard());
    let created = post(&f, &s, &c, &initial);
    assert_eq!(created.status, 200);
    let changed = edit(
        &f,
        &s,
        &a,
        "one",
        &replace("move", 1, data(all_day("2026-10-24", "2026-10-27"))),
    );
    assert_eq!(changed.status, 200);
    let stale = replace("stale", 1, standard());
    let conflict = edit(&f, &s, &b, "one", &stale);
    assert_eq!(conflict.status, 409);
    let deletion = remove("delete", 2);
    let gone = drop_event(&f, &s, &a, "one", &deletion);
    assert_eq!(gone.status, 200);
    assert_eq!(
        post(&f, &s, &a, &create("other", "other", standard())).status,
        200
    );
    assert!(f.admin(&["device", "revoke", "C"]).status.success());
    let mut ca = Terminal::new(&f, &s, a.clone());
    ca.sync(&f, &s);
    let before = f.snapshot();
    let generation = f.generation();
    let pid = s.pid;
    s.stop();
    let mut next = Server::start(&f);
    assert_ne!(pid, next.pid);
    assert!(f.snapshot() == before && f.generation() == generation);
    assert_eq!(post(&f, &next, &c, &initial).status, 401);
    assert!(edit(&f, &next, &b, "one", &stale).body == conflict.body);
    assert!(drop_event(&f, &next, &a, "one", &deletion).body == gone.body);
    assert_eq!(call(&f, &next, &a, "GET", "/events/one", None).status, 404);
    assert_eq!(
        call(&f, &next, &a, "GET", "/events/other", None).status,
        200
    );
    assert_eq!(
        call(&f, &next, &a, "GET", "/devices/me", None).body["acknowledged_cursor"],
        4
    );
    assert_eq!(
        post(&f, &next, &a, &create("revive", "one", standard())).body["error"],
        "event_deleted"
    );
    let mut cb = Terminal::new(&f, &next, b.clone());
    cb.sync(&f, &next);
    assert!(ca.state == cb.state);
    next.stop();
    f.assert_no_credentials_in_logs(&next.log, &[&a, &b, &c]);
    println!(
        "PASS calendar restart: real PID {pid} -> {}; generation, deleted state, cache, revocation and confirmation retained",
        next.pid
    );
}
