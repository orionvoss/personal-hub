use super::super::todos::{rehash_artifact, seed_v4, todo_history};
use super::*;
fn history(c: &Connection) -> Vec<Vec<String>> {
    let mut result = todo_history(c);
    for sql in [
        "SELECT json_array(id,version,deleted,data) FROM events ORDER BY id",
        "SELECT json_array(sequence,entity_type,event_id,event_data) FROM sync_changes ORDER BY sequence",
        "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM event_requests ORDER BY device_id,request_id",
    ] {
        result.push(
            c.prepare(sql)
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap(),
        );
    }
    result
}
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
    let mut restored = Fixture::new();
    let dest = restored.directory.path().join("restore");
    backup_ok(&restored, "restore", &artifact, Some(&dest));
    restored.db = dest.join("database.sqlite3");
    let mut twice = Fixture::new();
    let dest2 = twice.directory.path().join("restore");
    backup_ok(&twice, "restore", &artifact, Some(&dest2));
    twice.db = dest2.join("database.sqlite3");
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
#[test]
fn calendar_online_backup_with_real_event_http_writes_includes_committed_wal_transactions() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(
        post(&f, &s, &a, &create("first", "one", standard())).status,
        200
    );
    assert_eq!(
        post(
            &f,
            &s,
            &a,
            &create("gone", "gone", data(all_day("2026-10-24", "2026-10-27")))
        )
        .status,
        200
    );
    assert_eq!(
        drop_event(&f, &s, &a, "gone", &remove("drop", 1)).status,
        200
    );
    f.connection()
        .execute(
            "INSERT INTO _storage_probe(id,value) VALUES(1,?1)",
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
    wal.execute_batch("BEGIN; SELECT count(*) FROM events")
        .unwrap();
    assert_eq!(
        edit(
            &f,
            &s,
            &a,
            "one",
            &replace("wal-only", 1, data(all_day("2026-12-31", "2027-01-03")))
        )
        .status,
        200
    );
    let raw = f.directory.path().join("raw.sqlite3");
    fs::copy(&f.db, &raw).unwrap();
    assert_eq!(
        read_snapshot(&raw)
            .query_row("SELECT version FROM events WHERE id='one'", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
    let artifact = f.directory.path().join("online");
    let mut child = backup_command(&f, "create", &f.db, Some(&artifact))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut writes = 0;
    let deadline = Instant::now() + Duration::from_secs(20);
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline);
        let key = format!("during-{writes}");
        assert_eq!(
            post(&f, &s, &b, &create(&key, &key, standard())).status,
            200
        );
        writes += 1;
    }
    assert!(child.wait_with_output().unwrap().status.success());
    assert!(writes > 0);
    backup_ok(&f, "check", &artifact, None);
    let snapshot = read_snapshot(&artifact.join("database.sqlite3"));
    assert_eq!(
        snapshot
            .query_row("SELECT version FROM events WHERE id='one'", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(snapshot.query_row("SELECT count(*) FROM events e LEFT JOIN sync_changes c ON c.event_id=e.id AND c.version=e.version WHERE c.sequence IS NULL OR c.event_data IS NOT e.data OR c.deleted IS NOT e.deleted",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    let mut statement=snapshot.prepare("SELECT event_id,version,deleted,event_data,sequence,device_id FROM sync_changes WHERE entity_type='event' ORDER BY sequence").unwrap();
    let mut rows = statement.query([]).unwrap();
    let mut count = 0;
    while let Some(row) = rows.next().unwrap() {
        let data: Option<String> = row.get(3).unwrap();
        let data: Value = data
            .map(|s| serde_json::from_str(&s).unwrap())
            .unwrap_or(Value::Null);
        let event = json!({"id":row.get::<_,String>(0).unwrap(),"version":row.get::<_,i64>(1).unwrap(),"deleted":row.get::<_,bool>(2).unwrap(),"data":data});
        let seq: i64 = row.get(4).unwrap();
        let device: String = row.get(5).unwrap();
        let receipts:Vec<String>=snapshot.prepare("SELECT response_json FROM event_requests WHERE device_id=?1 AND response_status=200 AND json_extract(response_json,'$.sequence')=?2").unwrap().query_map((&device,seq),|r|r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(receipts.len(), 1);
        assert!(
            serde_json::from_str::<Value>(&receipts[0]).unwrap()
                == json!({"event":event,"sequence":seq})
        );
        count += 1;
    }
    assert!(count >= 4);
    assert_eq!(
        edit(&f, &s, &a, "one", &replace("outside-update", 2, standard())).status,
        200
    );
    assert_eq!(
        post(&f, &s, &a, &create("outside", "outside", standard())).status,
        200
    );
    assert_eq!(
        snapshot
            .query_row("SELECT version FROM events WHERE id='one'", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        snapshot
            .query_row("SELECT count(*) FROM events WHERE id='outside'", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap(),
        0
    );
    assert_eq!(
        wal.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    wal.execute_batch("ROLLBACK").unwrap();
    s.stop();
    assert_no_pending(&f);
    println!(
        "PASS calendar WAL snapshot: {writes} actual overlapping HTTP writes, {count} complete event transactions/receipts; WAL-only update included; later changes excluded"
    );
}
fn seed_v5(f: &Fixture) -> PathBuf {
    let header = seed_v4(f);
    let c = f.connection();
    c.execute_batch(include_str!("../../migrations/0005_time_todos.sql"))
        .unwrap();
    c.execute_batch("PRAGMA user_version=5; INSERT INTO todos VALUES('shared',2,0,'旧待办',1),('todo-gone',2,1,NULL,NULL)").unwrap();
    for (id, version, deleted, title, completed, key, operation) in [
        (
            "shared",
            1,
            false,
            Some("旧待办"),
            Some(false),
            "todo-create",
            r#"{"type":"create","title":"旧待办"}"#,
        ),
        (
            "shared",
            2,
            false,
            Some("旧待办"),
            Some(true),
            "todo-done",
            r#"{"type":"set_completed","completed":true}"#,
        ),
        (
            "todo-gone",
            1,
            false,
            Some("临时待办"),
            Some(false),
            "gone-create",
            r#"{"type":"create","title":"临时待办"}"#,
        ),
        (
            "todo-gone",
            2,
            true,
            None,
            None,
            "gone-delete",
            r#"{"type":"delete"}"#,
        ),
    ] {
        c.execute("INSERT INTO sync_changes(entity_type,todo_id,version,deleted,title,completed,device_id) VALUES('todo',?1,?2,?3,?4,?5,'legacy-A')",(id,version,deleted,title,completed)).unwrap();
        let request = format!(
            r#"{{"request_id":"{key}","todo_id":"{id}","base_version":{},"operation":{operation}}}"#,
            version - 1
        );
        let response = json!({"todo":{"id":id,"version":version,"deleted":deleted,"title":title,"completed":completed},"sequence":c.last_insert_rowid()});
        c.execute(
            "INSERT INTO todo_requests VALUES('legacy-A',?1,?2,200,?3)",
            (key, request, response.to_string()),
        )
        .unwrap();
    }
    c.close().unwrap();
    header
}
#[test]
fn calendar_schema_five_legacy_backup_is_strictly_checked_read_only_and_privately_upgraded() {
    let f = Fixture::new();
    let header = seed_v5(&f);
    let source = fs::read(&f.db).unwrap();
    let retained = todo_history(&f.connection());
    let old = f.generation();
    let artifact = f.directory.path().join("schema-five");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let bytes = artifact_bytes(&artifact);
    let manifest: Value = serde_json::from_slice(&bytes[1]).unwrap();
    assert_eq!(manifest["schema_version"], 5);
    backup_ok(&f, "check", &artifact, None);
    assert!(fs::read(&f.db).unwrap() == source && artifact_bytes(&artifact) == bytes);
    let mut r = Fixture::new();
    let target = r.directory.path().join("restored");
    backup_ok(&r, "restore", &artifact, Some(&target));
    r.db = target.join("database.sqlite3");
    let mut r2 = Fixture::new();
    let target2 = r2.directory.path().join("restored");
    backup_ok(&r2, "restore", &artifact, Some(&target2));
    r2.db = target2.join("database.sqlite3");
    for restored in [&r, &r2] {
        assert_eq!(restored.count("PRAGMA user_version"), 10);
        assert_eq!(restored.count("SELECT count(*) FROM events"), 0);
        assert!(todo_history(&restored.connection()) == retained);
    }
    assert!(r.generation() != old && r.generation() != r2.generation());
    let mut s = Server::start(&r);
    assert_eq!(call(&r, &s, &header, "GET", "/todos", None).status, 401);
    let a = r.add("new-A");
    let b = r.add("new-B");
    let mut ca = Terminal::new(&r, &s, a.clone());
    let mut cb = Terminal::new(&r, &s, b.clone());
    assert_eq!(
        post(&r, &s, &a, &create("early", "early", standard())).body["error"],
        "baseline_required"
    );
    ca.sync(&r, &s);
    cb.sync(&r, &s);
    assert!(ca.state == cb.state);
    assert_eq!(ca.item("todo", "shared")["completed"], true);
    assert_eq!(ca.item("todo", "todo-gone")["deleted"], true);
    assert_eq!(ca.item("record", "gone")["deleted"], true);
    assert_eq!(
        post(&r, &s, &a, &create("first", "shared", standard())).status,
        200
    );
    cb.sync(&r, &s);
    assert_eq!(cb.item("event", "shared")["version"], 1);
    s.stop();
    assert!(fs::read(&f.db).unwrap() == source && artifact_bytes(&artifact) == bytes);
    let bad = f.directory.path().join("inconsistent-schema-five");
    fs::create_dir(&bad).unwrap();
    for name in ["database.sqlite3", "manifest.json"] {
        fs::copy(artifact.join(name), bad.join(name)).unwrap();
    }
    let c = Connection::open(bad.join("database.sqlite3")).unwrap();
    c.execute("UPDATE todos SET completed=0 WHERE id='shared'", [])
        .unwrap();
    c.close().unwrap();
    rehash_artifact(&bad);
    let corrupted = artifact_bytes(&bad);
    assert_eq!(
        backup_command(&f, "check", &bad, None)
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    let bad_target = f.directory.path().join("rejected-old5");
    assert_eq!(
        backup_command(&f, "restore", &bad, Some(&bad_target))
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    assert!(!bad_target.exists() && artifact_bytes(&bad) == corrupted);
    // A normal startup also preserves old credentials, history and canonical receipts.
    let mut upgraded = Server::start(&f);
    assert!(f.generation() == old && todo_history(&f.connection()) == retained);
    let replay = push(
        &f,
        &upgraded,
        &header,
        &put("create-live", "live", 0, "version one"),
    );
    assert_eq!(replay.status, 200);
    let done = call(
        &f,
        &upgraded,
        &header,
        "PUT",
        "/todos/shared/completion",
        Some(&json!({"request_id":"todo-done","base_version":1,"completed":true})),
    );
    assert_eq!(done.status, 200);
    assert_eq!(done.body["todo"]["version"], 2);
    assert_eq!(f.count("SELECT count(*) FROM events"), 0);
    upgraded.stop();
    println!(
        "PASS schema-5 legacy: original bytes unchanged; strict old schema/business validation; private upgrade twice; record/todo histories and idempotency preserved; empty event baseline"
    );
}
#[test]
fn calendar_migration_six_failure_after_log_copy_rolls_back_all_pending_schema_changes() {
    let f = Fixture::new();
    let _header = seed_v5(&f);
    f.connection().execute_batch("CREATE TABLE event_requests(keep TEXT); INSERT INTO event_requests VALUES('owned fixture')").unwrap();
    let before = fs::read(&f.db).unwrap();
    let schema = f.rows("SELECT coalesce(sql,'') FROM sqlite_schema ORDER BY name");
    let state = todo_history(&f.connection());
    let old = f.generation();
    let output = f.command().output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(
        log.contains("migration 0006_calendar_events (version 6) failed")
            && !log.contains("HTTP server listening")
    );
    assert!(
        fs::read(&f.db).unwrap() == before
            && f.rows("SELECT coalesce(sql,'') FROM sqlite_schema ORDER BY name") == schema
            && todo_history(&f.connection()) == state
            && f.generation() == old
    );
    assert_eq!(f.count("PRAGMA user_version"), 5);
    assert_eq!(
        f.count("SELECT count(*) FROM sqlite_schema WHERE name='events'"),
        0
    );
    f.connection()
        .execute_batch("DROP TABLE event_requests")
        .unwrap();
    let mut s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 10);
    assert!(todo_history(&f.connection()) == state);
    s.stop();
}
#[test]
fn calendar_backup_validator_rejects_business_time_history_receipt_and_schema_corruption() {
    let f = Fixture::new();
    let a = f.add("A");
    let _b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(
        post(&f, &s, &a, &create("seed", "live", standard())).status,
        200
    );
    assert_eq!(
        edit(
            &f,
            &s,
            &a,
            "live",
            &replace("all", 1, data(all_day("2026-10-24", "2026-10-27")))
        )
        .status,
        200
    );
    assert_eq!(
        post(&f, &s, &a, &create("gone", "gone", standard())).status,
        200
    );
    assert_eq!(
        drop_event(&f, &s, &a, "gone", &remove("drop", 1)).status,
        200
    );
    assert_eq!(
        edit(&f, &s, &a, "live", &replace("conflict", 1, standard())).status,
        409
    );
    let artifact = f.directory.path().join("valid");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let state = f.snapshot();
    for (case, sql) in [
        ("missing-table", "DROP TABLE event_requests"),
        ("missing-index", "DROP INDEX events_timed_range"),
        (
            "current",
            "UPDATE events SET data=json_set(data,'$.title','changed') WHERE id='live'",
        ),
        (
            "blank-title",
            "UPDATE events SET data=json_set(data,'$.title',char(8195)) WHERE id='live'",
        ),
        (
            "history",
            "UPDATE sync_changes SET event_data=json_set(event_data,'$.location','changed') WHERE event_id='live' AND version=1",
        ),
        (
            "invalid-date",
            "UPDATE events SET data=json_set(data,'$.time.start_date','2026-02-29') WHERE id='live'",
        ),
        (
            "empty-interval",
            "UPDATE events SET data=json_set(data,'$.time.end_date','2026-10-24') WHERE id='live'; UPDATE sync_changes SET event_data=json_set(event_data,'$.time.end_date','2026-10-24') WHERE event_id='live' AND version=2",
        ),
        (
            "unknown-zone",
            "UPDATE sync_changes SET event_data=json_set(event_data,'$.time.time_zone','Unknown') WHERE event_id='live' AND version=1",
        ),
        (
            "both-types",
            "UPDATE sync_changes SET event_data=json_set(event_data,'$.time.start_at','2026-10-24T00:00:00Z') WHERE event_id='live' AND version=2",
        ),
        (
            "resurrection",
            "UPDATE events SET deleted=0,data=(SELECT event_data FROM sync_changes WHERE event_id='gone' AND version=1) WHERE id='gone'",
        ),
        (
            "missing-receipt",
            "DELETE FROM event_requests WHERE request_id='seed'",
        ),
        (
            "duplicate-receipt",
            "INSERT INTO event_requests SELECT device_id,'duplicate',json_set(request_json,'$.request_id','duplicate'),response_status,response_json FROM event_requests WHERE request_id='seed'",
        ),
        (
            "wrong-request",
            "UPDATE event_requests SET request_json=json_set(request_json,'$.base_version',3) WHERE request_id='all'",
        ),
        (
            "wrong-response",
            "UPDATE event_requests SET response_json=json_set(response_json,'$.event.data.time.end_date','2026-10-28') WHERE request_id='all'",
        ),
        (
            "wrong-device",
            "UPDATE event_requests SET device_id='B' WHERE request_id='seed'",
        ),
        (
            "wrong-conflict",
            "UPDATE event_requests SET response_json=json_set(response_json,'$.current.version',1) WHERE request_id='conflict'",
        ),
        ("wrong-sequence", "UPDATE sqlite_sequence SET seq=seq+1"),
        ("future", "PRAGMA user_version=99"),
        (
            "missing-version",
            "PRAGMA ignore_check_constraints=ON; UPDATE sync_changes SET version=4 WHERE event_id='live' AND version=2",
        ),
    ] {
        let bad = f.directory.path().join(case);
        fs::create_dir(&bad).unwrap();
        fs::set_permissions(&bad, fs::Permissions::from_mode(0o700)).unwrap();
        for name in ["database.sqlite3", "manifest.json"] {
            fs::copy(artifact.join(name), bad.join(name)).unwrap();
        }
        let c = Connection::open(bad.join("database.sqlite3")).unwrap();
        c.execute_batch(sql).unwrap();
        c.close().unwrap();
        rehash_artifact(&bad);
        let bytes = artifact_bytes(&bad);
        let target = f.directory.path().join(format!("restore-{case}"));
        assert_eq!(
            backup_command(&f, "check", &bad, None)
                .output()
                .unwrap()
                .status
                .code(),
            Some(1),
            "corrupt calendar accepted"
        );
        assert_eq!(
            backup_command(&f, "restore", &bad, Some(&target))
                .output()
                .unwrap()
                .status
                .code(),
            Some(1)
        );
        assert!(!target.exists() && artifact_bytes(&bad) == bytes);
        assert_no_pending(&f);
    }
    assert!(f.snapshot() == state);
    s.stop();
}

#[test]
fn calendar_pending_five_and_six_fail_as_one_transaction_from_version_four() {
    let f = Fixture::new();
    let _header = seed_v4(&f);
    f.connection().execute_batch("CREATE TABLE event_requests(keep TEXT); INSERT INTO event_requests VALUES('owned fixture')").unwrap();
    let bytes = fs::read(&f.db).unwrap();
    let history = crate::backup_restore::historical_state(&f.connection());
    let schema = f.rows("SELECT coalesce(sql,'') FROM sqlite_schema ORDER BY name");
    let output = f.command().output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("migration 0006_calendar_events (version 6) failed")
    );
    assert_eq!(f.count("PRAGMA user_version"), 4);
    assert_eq!(
        f.count("SELECT count(*) FROM sqlite_schema WHERE name IN ('todos','events')"),
        0
    );
    assert!(
        fs::read(&f.db).unwrap() == bytes
            && f.rows("SELECT coalesce(sql,'') FROM sqlite_schema ORDER BY name") == schema
    );
    assert!(crate::backup_restore::historical_state(&f.connection()) == history);
    f.connection()
        .execute_batch("DROP TABLE event_requests")
        .unwrap();
    let mut s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 10);
    s.stop();
}
