use super::*;

#[test]
fn recurrence_wal_snapshot_restores_all_authority_and_two_baselines_across_new_processes() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(
        post(&f, &s, &a, &create("series", "series", standard(), daily())).status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/series/instances/1",
            Some(&instance("moved", 1, data("2027-01-01", "2027-01-03")))
        )
        .status,
        200
    );
    assert_eq!(
        post(
            &f,
            &s,
            &a,
            &create(
                "gone",
                "gone",
                standard(),
                rule("daily", 1, json!({"type":"never"}))
            )
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/gone",
            Some(&remove("gone-delete", 1))
        )
        .status,
        200
    );
    assert_eq!(
        push(&f, &s, &a, &put("shared", "shared", 0, "legacy fixture")).status,
        200
    );
    assert_eq!(call(&f,&s,&a,"POST","/todos",Some(&json!({"request_id":"shared","id":"shared","base_version":0,"title":"todo fixture"}))).status,200);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/events",
            Some(&json!({"request_id":"shared","id":"shared","base_version":0,"data":standard()}))
        )
        .status,
        200
    );
    let stale = instance("stale", 1, standard());
    let conflict = call(
        &f,
        &s,
        &b,
        "PUT",
        "/event-series/series/instances/3",
        Some(&stale),
    );
    assert_eq!(conflict.status, 409);
    f.connection()
        .execute(
            "INSERT INTO _storage_probe VALUES(1,?1,1)",
            ["p".repeat(8 * 1024 * 1024)],
        )
        .unwrap();
    let wal = f.connection();
    assert_eq!(
        wal.query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM calendar_series")
        .unwrap();
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/series/instances/2",
            Some(&remove("wal-cancel", 2))
        )
        .status,
        200
    );
    let raw = f.directory.path().join("raw.sqlite3");
    fs::copy(&f.db, &raw).unwrap();
    assert_eq!(
        read_snapshot(&raw)
            .query_row(
                "SELECT version FROM calendar_series WHERE id='series'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        2
    );
    let artifact = f.directory.path().join("snapshot");
    let mut child = backup_command(&f, "create", &f.db, Some(&artifact))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut writes = 0;
    let deadline = Instant::now() + Duration::from_secs(20);
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline);
        let id = format!("during-{writes}");
        assert_eq!(
            post(&f, &s, &b, &create(&id, &id, standard(), daily())).status,
            200
        );
        writes += 1;
    }
    assert!(child.wait_with_output().unwrap().status.success());
    assert!(writes > 0);
    backup_ok(&f, "check", &artifact, None);
    let bytes = artifact_bytes(&artifact);
    let snapshot = read_snapshot(&artifact.join("database.sqlite3"));
    let expected = series_history(&snapshot);
    assert_eq!(
        snapshot
            .query_row(
                "SELECT version FROM calendar_series WHERE id='series'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        3
    );
    let baseline: i64 = snapshot
        .query_row("SELECT max(sequence) FROM sync_changes", [], |r| r.get(0))
        .unwrap();
    let old = f.generation();
    let new_body = instance("after-backup", 3, data("2028-02-01", "2028-02-02"));
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/series/instances/1",
            Some(&new_body)
        )
        .status,
        200
    );
    wal.execute_batch("ROLLBACK").unwrap();
    let restored = restore_fixture(&artifact, "restored");
    let twice = restore_fixture(&artifact, "restored");
    assert_ne!(old, restored.generation());
    assert_ne!(twice.generation(), restored.generation());
    assert!(
        series_history(&restored.connection()) == expected
            && series_history(&twice.connection()) == expected
    );
    assert!(artifact_bytes(&artifact) == bytes);
    assert_eq!(
        restored.count("SELECT baseline_sequence FROM sync_history"),
        baseline
    );
    let mut rs = Server::start(&restored);
    assert_eq!(
        call(&restored, &rs, &a, "GET", "/event-series/series", None).status,
        401
    );
    let ra = restored.add("restored-A");
    let rb = restored.add("restored-B");
    for body in [
        instance("early", 3, standard()),
        instance("stale", 1, standard()),
    ] {
        assert_eq!(
            call(
                &restored,
                &rs,
                &ra,
                "PUT",
                "/event-series/series/instances/0",
                Some(&body)
            )
            .body["error"],
            "baseline_required"
        );
    }
    assert_eq!(
        request_text_generation(
            &restored,
            &rs.address,
            Some(&ra),
            "GET",
            "/event-series/series",
            None,
            Some(&old)
        )
        .body["error"],
        "sync_generation_mismatch"
    );
    let mut ca = Terminal::new(&restored, &rs, ra.clone());
    let mut cb = Terminal::new(&restored, &rs, rb.clone());
    ca.sync(&restored, &rs);
    cb.sync(&restored, &rs);
    assert!(ca.state == cb.state);
    for kind in ["record", "todo", "event"] {
        assert!(ca.state.contains_key(&(kind.into(), "shared".into())));
    }
    assert_eq!(ca.item("series", "gone")["deleted"], true);
    assert_eq!(
        ca.item("series", "series")["data"]["exceptions"][1]["cancelled"],
        true
    );
    assert_eq!(
        positions(&query(
            &restored,
            &rs,
            &ra,
            "2027-01-01",
            "2027-01-03",
            "UTC"
        ))
        .iter()
        .filter(|p| **p == 1)
        .count(),
        1
    );
    let cancelled = query(&restored, &rs, &ra, "2026-10-27", "2026-10-28", "UTC");
    assert!(
        !cancelled.body["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["series_id"] == "series")
    );
    let updated = call(
        &restored,
        &rs,
        &ra,
        "PUT",
        "/event-series/series/instances/0",
        Some(&instance("new", 3, data("2027-02-01", "2027-02-02"))),
    );
    assert_eq!(updated.status, 200);
    ca.sync(&restored, &rs);
    cb.sync(&restored, &rs);
    assert!(ca.state == cb.state);
    let retained = restored.snapshot();
    let generation = restored.generation();
    let pid = rs.pid;
    rs.stop();
    let mut next = Server::start(&restored);
    assert_ne!(pid, next.pid);
    assert_eq!(generation, restored.generation());
    assert!(restored.snapshot() == retained);
    assert!(
        call(
            &restored,
            &next,
            &ra,
            "PUT",
            "/event-series/series/instances/0",
            Some(&instance("new", 3, data("2027-02-01", "2027-02-02")))
        )
        .body
            == updated.body
    );
    let again = restored.directory.path().join("again");
    backup_ok(&restored, "create", &restored.db, Some(&again));
    backup_ok(&restored, "check", &again, None);
    next.stop();
    s.stop();
    assert_no_pending(&f);
    assert_no_pending(&restored);
    assert_no_pending(&twice);
    println!(
        "PASS recurrence WAL/restore: {writes} overlapping series writes; complete four-type baselines, moved/cancelled/deleted authority, receipts and new PID retained"
    );
}
