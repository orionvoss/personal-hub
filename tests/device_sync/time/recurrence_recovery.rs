use super::recurrence::{create, daily, data, instance, post, remove, rule, standard};
use super::*;

#[test]
fn recurrence_wal_snapshot_restore_and_corruption_rejection() {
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
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/todos",
            Some(&json!({"request_id":"shared","id":"shared","base_version":0,"title":"todo fixture"}))
        )
        .status,
        200
    );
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
    let wal = f.connection();
    wal.pragma_update(None, "journal_mode", "WAL").unwrap();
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
    assert_eq!(
        call(
            &f,
            &s,
            &b,
            "PUT",
            "/event-series/series/instances/3",
            Some(&instance("stale", 1, standard()))
        )
        .status,
        409
    );
    let artifact = f.directory.path().join("snapshot");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    wal.execute_batch("ROLLBACK").unwrap();
    let bytes = artifact_bytes(&artifact);
    let old = f.generation();
    let restored = restore_fixture(&artifact, "restored");
    assert_ne!(old, restored.generation());

    let mut rs = Server::start(&restored);
    assert_eq!(
        call(&restored, &rs, &a, "GET", "/event-series/series", None).status,
        401
    );
    let ra = restored.add("restored-A");
    let rb = restored.add("restored-B");
    assert_eq!(
        call(
            &restored,
            &rs,
            &ra,
            "PUT",
            "/event-series/series/instances/0",
            Some(&instance("early", 3, standard()))
        )
        .body["error"],
        "baseline_required"
    );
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
    let updated = call(
        &restored,
        &rs,
        &ra,
        "PUT",
        "/event-series/series/instances/0",
        Some(&instance("new", 3, data("2027-02-01", "2027-02-02"))),
    );
    assert_eq!(updated.status, 200);
    rs.stop();
    let mut next = Server::start(&restored);
    assert_eq!(
        call(
            &restored,
            &next,
            &ra,
            "PUT",
            "/event-series/series/instances/0",
            Some(&instance("new", 3, data("2027-02-01", "2027-02-02")))
        )
        .body,
        updated.body
    );
    next.stop();
    s.stop();

    assert_corruptions_rejected(
        &f,
        &artifact,
        &[
            (
                "bad-interval",
                "UPDATE calendar_series SET data=json_set(data,'$.rule.interval',0)",
            ),
            (
                "bad-exception-pos",
                "UPDATE calendar_series SET data=json_set(data,'$.exceptions[0].position',999999)",
            ),
            (
                "missing-exception",
                "UPDATE calendar_series SET data=json_remove(data,'$.exceptions[1]'); UPDATE sync_changes SET series_data=json_remove(series_data,'$.exceptions[1]') WHERE entity_type='series' AND version=3",
            ),
            (
                "bad-history-date",
                "UPDATE sync_changes SET series_data=json_set(series_data,'$.event.time.start_date','2026-02-30') WHERE entity_type='series' AND version=1",
            ),
            (
                "bad-receipt-req",
                "UPDATE series_requests SET request_json=json_set(request_json,'$.operation.position',3) WHERE request_id='moved'",
            ),
            (
                "bad-conflict-res",
                "UPDATE series_requests SET response_json=json_set(response_json,'$.current.version',1) WHERE request_id='stale'",
            ),
            (
                "missing-receipt",
                "DELETE FROM series_requests WHERE request_id='wal-cancel'",
            ),
            ("missing-table", "DROP TABLE series_requests"),
        ],
    );
    assert!(artifact_bytes(&artifact) == bytes);
    assert_no_pending(&f);
    assert_no_pending(&restored);
}
