use super::*;

#[test]
fn calendar_current_backup_restore_two_new_baselines_and_business_survive_real_restart() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut original = Server::start(&f);
    let initial = create("shared", "shared", standard());
    assert_eq!(post(&f, &original, &a, &initial).status, 200);
    assert_eq!(
        edit(
            &f,
            &original,
            &b,
            "shared",
            &replace("move", 1, data(all_day("2026-12-31", "2027-01-03")))
        )
        .status,
        200
    );
    assert_eq!(
        post(&f, &original, &a, &create("gone", "gone", standard())).status,
        200
    );
    assert_eq!(
        drop_event(&f, &original, &b, "gone", &remove("delete", 1)).status,
        200
    );
    assert_eq!(
        push(
            &f,
            &original,
            &a,
            &put("shared", "shared", 0, "legacy fixture")
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &original,
            &a,
            "POST",
            "/todos",
            Some(&json!({"request_id":"shared","id":"shared","base_version":0,"title":"模拟待办"}))
        )
        .status,
        200
    );
    let conflict = replace("old-conflict", 1, standard());
    assert_eq!(edit(&f, &original, &a, "shared", &conflict).status, 409);
    let mut before_a = Terminal::new(&f, &original, a.clone());
    before_a.sync(&f, &original);
    let mut before_b = Terminal::new(&f, &original, b.clone());
    before_b.sync(&f, &original);
    let artifact = f.directory.path().join("calendar-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let bytes = artifact_bytes(&artifact);
    let retained = history(&read_snapshot(&artifact.join("database.sqlite3")));
    let old = f.generation();
    assert_eq!(
        post(&f, &original, &a, &create("outside", "outside", standard())).status,
        200
    );
    assert!(f.admin(&["device", "revoke", "B"]).status.success());
    let source = f.snapshot();
    let restored = restore_fixture(&artifact, "restore");
    let twice = restore_fixture(&artifact, "restore");
    assert!(
        old != restored.generation()
            && old != twice.generation()
            && restored.generation() != twice.generation()
    );
    for r in [&restored, &twice] {
        assert!(history(&r.connection()) == retained);
        assert_eq!(r.count("SELECT count(*) FROM events WHERE id='outside'"), 0);
        assert_eq!(r.count("SELECT baseline_sequence FROM sync_history"), 6);
        assert_eq!(r.count("SELECT count(*) FROM devices WHERE revoked!=1 OR acknowledged_cursor!=0 OR baseline_required!=1 OR baseline_seen_cursor!=-1"),0);
        assert_eq!(
            fs::metadata(&r.db).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let mut s = Server::start(&restored);
    let mut second = Server::start(&twice);
    for h in [&a, &b] {
        for (method, path, body) in [
            ("GET", "/events/shared", None),
            ("POST", "/events", Some(initial.clone())),
            ("PUT", "/events/shared", Some(conflict.clone())),
            ("GET", "/sync/changes?after=3", None),
            ("POST", "/sync/ack", Some(json!({"cursor":3}))),
        ] {
            assert_eq!(
                request_text_generation(
                    &restored,
                    &s.address,
                    Some(h),
                    method,
                    path,
                    body.as_ref().map(Value::to_string).as_deref(),
                    Some(&old)
                )
                .status,
                401
            );
        }
    }
    assert_eq!(post(&twice, &second, &a, &initial).status, 401);
    let ra = restored.add("new-A");
    let rb = restored.add("new-B");
    let generation = restored.generation();
    for (method, path, body) in [
        ("GET", "/events/shared", None),
        (
            "PUT",
            "/events/shared",
            Some(replace("matches-base", 2, standard())),
        ),
        ("GET", "/sync/changes?after=3", None),
        ("POST", "/sync/ack", Some(json!({"cursor":3}))),
    ] {
        assert_eq!(
            request_text_generation(
                &restored,
                &s.address,
                Some(&ra),
                method,
                path,
                body.as_ref().map(Value::to_string).as_deref(),
                Some(&old)
            )
            .body["error"],
            "sync_generation_mismatch"
        );
    }
    for (method, path, body) in [
        ("POST", "/events", create("early", "early", standard())),
        (
            "PUT",
            "/events/shared",
            replace("early-edit", 2, standard()),
        ),
        ("DELETE", "/events/shared", remove("early-delete", 2)),
    ] {
        assert_eq!(
            call(&restored, &s, &ra, method, path, Some(&body)).body["error"],
            "baseline_required"
        );
    }
    assert_eq!(
        pull(&restored, &s, &ra, 3, 2).body["error"],
        "baseline_required"
    );
    assert_eq!(
        call(
            &restored,
            &s,
            &ra,
            "POST",
            "/sync/ack",
            Some(&json!({"cursor":6}))
        )
        .body["error"],
        "baseline_required"
    );
    let mut ca = Terminal::new(&restored, &s, ra.clone());
    let mut cb = Terminal::new(&restored, &s, rb.clone());
    ca.sync(&restored, &s);
    cb.sync(&restored, &s);
    assert!(ca.state == before_a.state && ca.state == cb.state);
    assert_eq!(ca.item("event", "gone")["deleted"], true);
    assert_eq!(ca.item("todo", "shared")["version"], 1);
    assert_eq!(ca.item("record", "shared")["version"], 1);
    let new = create("fresh", "fresh", standard());
    let success = post(&restored, &s, &ra, &new);
    assert_eq!(success.status, 200);
    cb.sync(&restored, &s);
    assert_eq!(
        edit(
            &restored,
            &s,
            &rb,
            "fresh",
            &replace("move", 1, data(all_day("2026-10-24", "2026-10-27")))
        )
        .status,
        200
    );
    let stale = replace("stale", 1, standard());
    let rejected = edit(&restored, &s, &ra, "fresh", &stale);
    assert_eq!(rejected.status, 409);
    ca.sync(&restored, &s);
    let deletion = remove("delete-fresh", 2);
    let gone = drop_event(&restored, &s, &ra, "fresh", &deletion);
    assert_eq!(gone.status, 200);
    ca.sync(&restored, &s);
    cb.sync(&restored, &s);
    assert!(ca.state == cb.state);
    assert_eq!(
        post(&restored, &s, &rb, &create("revive", "gone", standard())).body["error"],
        "event_deleted"
    );
    assert_eq!(
        request_text_generation(
            &restored,
            &s.address,
            Some(&ra),
            "POST",
            "/events",
            Some(&new.to_string()),
            Some(&old)
        )
        .body["error"],
        "sync_generation_mismatch"
    );
    let state = restored.snapshot();
    let pid = s.pid;
    s.stop();
    let mut next = Server::start(&restored);
    assert_ne!(pid, next.pid);
    assert!(restored.generation() == generation && restored.snapshot() == state);
    assert!(post(&restored, &next, &ra, &new).body == success.body);
    assert!(edit(&restored, &next, &ra, "fresh", &stale).body == rejected.body);
    assert!(drop_event(&restored, &next, &ra, "fresh", &deletion).body == gone.body);
    for h in [&ra, &rb] {
        assert_eq!(
            call(&restored, &next, h, "GET", "/devices/me", None).body["acknowledged_cursor"],
            9
        );
    }
    let again = restored.directory.path().join("new-history-backup");
    backup_ok(&restored, "create", &restored.db, Some(&again));
    backup_ok(&restored, "check", &again, None);
    next.stop();
    second.stop();
    original.stop();
    assert!(f.snapshot() == source && artifact_bytes(&artifact) == bytes);
    for r in [&f, &restored, &twice] {
        assert_no_pending(r);
    }
    println!(
        "PASS calendar restore: three-type baselines and tombstones; two distinct histories; old credentials/generation refused; new success/conflict/ack retained across PID {pid} -> {}",
        next.pid
    );
}
