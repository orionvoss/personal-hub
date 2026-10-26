use super::super::todos::{rehash_artifact, seed_v4};
use super::*;
fn series_history(c: &Connection) -> Vec<Vec<String>> {
    [
        "SELECT json_array(id,version,deleted,data) FROM calendar_series ORDER BY id",
        "SELECT json_array(sequence,entity_type,series_id,series_data) FROM sync_changes ORDER BY sequence",
        "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM series_requests ORDER BY device_id,request_id",
    ].iter().map(|sql|c.prepare(sql).unwrap().query_map([],|r|r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()).collect()
}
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
    let mut restored = Fixture::new();
    let dest = restored.directory.path().join("restored");
    backup_ok(&restored, "restore", &artifact, Some(&dest));
    restored.db = dest.join("database.sqlite3");
    let mut twice = Fixture::new();
    let dest2 = twice.directory.path().join("restored");
    backup_ok(&twice, "restore", &artifact, Some(&dest2));
    twice.db = dest2.join("database.sqlite3");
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
#[test]
fn recurrence_backup_strictly_rejects_rule_exception_history_and_receipt_corruption() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    assert_eq!(
        post(&f, &s, &a, &create("create", "one", standard(), daily())).status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/one/instances/1",
            Some(&instance("move", 1, data("2027-01-01", "2027-01-03")))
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
            "/event-series/one/instances/2",
            Some(&remove("cancel", 2))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/one/instances/0",
            Some(&instance("conflict", 1, standard()))
        )
        .status,
        409
    );
    let source = f.directory.path().join("good");
    backup_ok(&f, "create", &f.db, Some(&source));
    let source_bytes = artifact_bytes(&source);
    let cases = [
        "UPDATE calendar_series SET data=json_set(data,'$.rule.interval',0)",
        "UPDATE calendar_series SET data=json_set(data,'$.exceptions[0].position',999999)",
        "UPDATE calendar_series SET data=json_set(data,'$.exceptions[1].cancelled',json('false'))",
        "UPDATE calendar_series SET data=json_remove(data,'$.exceptions[1]'); UPDATE sync_changes SET series_data=json_remove(series_data,'$.exceptions[1]') WHERE entity_type='series' AND version=3",
        "UPDATE sync_changes SET series_data=json_set(series_data,'$.event.time.start_date','2026-02-30') WHERE entity_type='series' AND version=1",
        "UPDATE series_requests SET request_json=json_set(request_json,'$.operation.unhandled',null) WHERE request_id='move'",
        "UPDATE series_requests SET request_json=json_set(request_json,'$.operation.position',3) WHERE request_id='move'",
        "UPDATE series_requests SET response_json=json_set(response_json,'$.series.data.exceptions[0].position',4) WHERE request_id='move'",
        "UPDATE series_requests SET response_json=json_set(response_json,'$.current.version',1) WHERE request_id='conflict'",
        "DELETE FROM series_requests WHERE request_id='cancel'",
        "UPDATE series_requests SET response_json=json_set(response_json,'$.sequence',1) WHERE request_id='move'",
        "UPDATE calendar_series SET version=2",
        "DROP TABLE series_requests",
        "DROP TABLE calendar_series",
    ];
    for (i, sql) in cases.iter().enumerate() {
        let bad = f.directory.path().join(format!("bad-{i}"));
        fs::create_dir(&bad).unwrap();
        for name in ["database.sqlite3", "manifest.json"] {
            fs::copy(source.join(name), bad.join(name)).unwrap();
        }
        let c = Connection::open(bad.join("database.sqlite3")).unwrap();
        c.pragma_update(None, "foreign_keys", false).unwrap();
        c.execute_batch(sql).unwrap();
        c.close().unwrap();
        rehash_artifact(&bad);
        let bytes = artifact_bytes(&bad);
        assert!(
            !backup_command(&f, "check", &bad, None)
                .output()
                .unwrap()
                .status
                .success(),
            "corruption accepted at case {i}"
        );
        let target = f.directory.path().join(format!("reject-{i}"));
        assert!(
            !backup_command(&f, "restore", &bad, Some(&target))
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(!target.exists());
        assert!(artifact_bytes(&bad) == bytes);
    }
    assert!(artifact_bytes(&source) == source_bytes);
    s.stop();
    assert_no_pending(&f);
}
fn seed_v6(f: &Fixture) -> (PathBuf, String, String) {
    let header = seed_v4(f);
    let c = f.connection();
    c.execute_batch(include_str!("../../migrations/0005_time_todos.sql"))
        .unwrap();
    c.execute_batch(include_str!("../../migrations/0006_calendar_events.sql"))
        .unwrap();
    c.execute_batch("PRAGMA user_version=6").unwrap();
    let old_data = json!({"title":"legacy event","description":null,"location":null,"time":{"type":"all_day","start_date":"2026-10-25","end_date":"2026-10-26"}});
    let first=r#"{"request_id":"legacy-event-create","event_id":"legacy-event","base_version":0,"operation":{"type":"create","data":{"title":"legacy event","description":null,"location":null,"time":{"type":"all_day","start_date":"2026-10-25","end_date":"2026-10-26"}}}}"#.to_owned();
    c.execute(
        "INSERT INTO events VALUES('legacy-event',1,0,?1)",
        [old_data.to_string()],
    )
    .unwrap();
    c.execute("INSERT INTO sync_changes(entity_type,event_id,version,deleted,event_data,device_id) VALUES('event','legacy-event',1,0,?1,'legacy-A')",[old_data.to_string()]).unwrap();
    let seq = c.last_insert_rowid();
    let event = json!({"id":"legacy-event","version":1,"deleted":false,"data":old_data});
    c.execute(
        "INSERT INTO event_requests VALUES('legacy-A','legacy-event-create',?1,200,?2)",
        (&first, json!({"event":event,"sequence":seq}).to_string()),
    )
    .unwrap();
    let conflict=r#"{"request_id":"legacy-event-conflict","event_id":"legacy-event","base_version":0,"operation":{"type":"replace","data":{"title":"legacy event","description":null,"location":null,"time":{"type":"all_day","start_date":"2026-10-25","end_date":"2026-10-26"}}}}"#.to_owned();
    c.execute(
        "INSERT INTO event_requests VALUES('legacy-A','legacy-event-conflict',?1,409,?2)",
        (
            &conflict,
            json!({"error":"version_conflict","current":event}).to_string(),
        ),
    )
    .unwrap();
    (header, first, conflict)
}
#[test]
fn recurrence_schema_six_backup_and_old_canonical_requests_and_receipts_remain_strict() {
    let f = Fixture::new();
    let (a, canonical, conflict_canonical) = seed_v6(&f);
    let artifact = f.directory.path().join("legacy-six");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let bytes = artifact_bytes(&artifact);
    backup_ok(&f, "check", &artifact, None);
    assert_eq!(f.count("PRAGMA user_version"), 6);
    assert_eq!(
        read_snapshot(&artifact.join("database.sqlite3"))
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        6
    );
    for n in 0..2 {
        let mut restored = Fixture::new();
        let dest = restored.directory.path().join(format!("restore-{n}"));
        backup_ok(&restored, "restore", &artifact, Some(&dest));
        restored.db = dest.join("database.sqlite3");
        assert_eq!(restored.count("PRAGMA user_version"), 10);
        assert_eq!(restored.count("SELECT count(*) FROM calendar_series"), 0);
        assert_eq!(
            restored.rows(
                "SELECT request_json FROM event_requests WHERE request_id='legacy-event-create'"
            ),
            std::slice::from_ref(&canonical)
        );
        assert_eq!(
            restored.rows(
                "SELECT request_json FROM event_requests WHERE request_id='legacy-event-conflict'"
            ),
            std::slice::from_ref(&conflict_canonical)
        );
        let new = restored.add("new-A");
        let mut s = Server::start(&restored);
        let mut terminal = Terminal::new(&restored, &s, new.clone());
        terminal.sync(&restored, &s);
        assert_eq!(terminal.item("event", "legacy-event")["version"], 1);
        s.stop();
        assert_no_pending(&restored);
    }
    let mut s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 10);
    let body = json!({"request_id":"legacy-event-create","id":"legacy-event","base_version":0,"data":data("2026-10-25","2026-10-26")});
    let mut body = body;
    body["data"]["title"] = json!("legacy event");
    let receipt = call(&f, &s, &a, "POST", "/events", Some(&body));
    assert_eq!(receipt.status, 200);
    assert_eq!(receipt.body["event"]["version"], 1);
    body["request_id"] = json!("legacy-event-conflict");
    body.as_object_mut().unwrap().remove("id");
    let receipt = call(&f, &s, &a, "PUT", "/events/legacy-event", Some(&body));
    assert_eq!(receipt.status, 409);
    assert_eq!(
        f.rows("SELECT request_json FROM event_requests WHERE request_id='legacy-event-create'"),
        [canonical]
    );
    assert!(artifact_bytes(&artifact) == bytes);
    s.stop();
}
#[test]
fn recurrence_migration_seven_failure_after_log_rebuild_rolls_back_all_pending_versions() {
    for from in [4, 6] {
        let f = Fixture::new();
        if from == 6 {
            seed_v6(&f);
        } else {
            seed_v4(&f);
        }
        f.connection().execute_batch("CREATE TABLE series_requests(marker TEXT); INSERT INTO series_requests VALUES('retained fixture')").unwrap();
        let before = fs::read(&f.db).unwrap();
        let output = f.command().output().unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("migration 0007_recurring_events (version 7) failed")
        );
        assert_eq!(f.count("PRAGMA user_version"), from);
        assert!(fs::read(&f.db).unwrap() == before);
        assert_eq!(
            f.count("SELECT count(*) FROM sqlite_schema WHERE name='calendar_series'"),
            0
        );
        assert_eq!(
            f.rows("SELECT marker FROM series_requests"),
            ["retained fixture"]
        );
    }
}
