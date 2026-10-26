use super::*;
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde_json::{Value, json};

fn table() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("CREATE TABLE todos(id TEXT PRIMARY KEY,version INTEGER,deleted INTEGER,title TEXT,completed INTEGER,deadline TEXT)").unwrap();
    c
}
fn seed(c: &Connection, id: &str, deadline: Option<Value>, completed: bool) {
    c.execute(
        "INSERT INTO todos VALUES(?1,1,0,'test',?2,?3)",
        (id, completed, deadline.map(|v| v.to_string())),
    )
    .unwrap();
}
fn ids(c: &mut Connection, due: &str, status: &str, zone: &str, at: &str) -> Vec<String> {
    let tx = c.transaction().unwrap();
    let query =
        serde_json::from_value(json!({"due":due,"status":status,"time_zone":zone})).unwrap();
    queries::list_at(&tx, query, at.parse::<DateTime<Utc>>().unwrap())
        .ok()
        .unwrap()
        .body["todos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["id"].as_str().unwrap().to_owned())
        .collect()
}
#[test]
fn legacy_canonical_requests_and_absent_deadline_snapshots_keep_exact_bytes() {
    for original in [
        r#"{"request_id":"key","todo_id":"t","base_version":0,"operation":{"type":"create","title":"test"}}"#,
        r#"{"request_id":"key","todo_id":"t","base_version":1,"operation":{"type":"set_title","title":"test"}}"#,
        r#"{"request_id":"key","todo_id":"t","base_version":1,"operation":{"type":"set_completed","completed":true}}"#,
        r#"{"request_id":"key","todo_id":"t","base_version":1,"operation":{"type":"delete"}}"#,
    ] {
        let m: Mutation = serde_json::from_str(original).unwrap();
        assert!(m.valid() && m.legacy());
        assert_eq!(serde_json::to_string(&m).unwrap(), original);
    }
    let original = r#"{"id":"t","version":1,"deleted":false,"title":"test","completed":false}"#;
    let todo: Todo = serde_json::from_str(original).unwrap();
    assert_eq!(serde_json::to_string(&todo).unwrap(), original);
}

#[test]
fn deadline_types_normalize_nanoseconds_validate_and_preserve_other_state() {
    let mut m: Mutation = serde_json::from_value(json!({"request_id":"a","todo_id":"t","base_version":0,
        "operation":{"type":"create_with_deadline","title":"test","deadline":{"type":"instant","at":"2026-10-26T10:00:00.123456789+08:00","time_zone":"Asia/Hong_Kong"}}})).unwrap();
    m.normalize().unwrap();
    let t = m.apply(None).unwrap();
    assert_eq!(
        serde_json::to_value(&t).unwrap()["deadline"]["at"],
        "2026-10-26T02:00:00.123456789Z"
    );
    for operation in [
        json!({"type":"set_title","title":"changed"}),
        json!({"type":"set_completed","completed":true}),
    ] {
        let m: Mutation = serde_json::from_value(
            json!({"request_id":"b","todo_id":"t","base_version":1,"operation":operation}),
        )
        .unwrap();
        assert_eq!(m.apply(Some(&t)).unwrap().deadline, t.deadline);
    }
    for invalid in [
        json!({"type":"date","date":"2025-02-29"}),
        json!({"type":"date","date":"2026-1-01"}),
        json!({"type":"instant","at":"2026-01-01T00:00:00.1234567890Z","time_zone":"UTC"}),
        json!({"type":"instant","at":"2026-01-01T00:00:00Z","time_zone":"invalid"}),
    ] {
        let mut d: Deadline = serde_json::from_value(invalid).unwrap();
        assert!(d.normalize().is_err());
    }
    let del: Mutation = serde_json::from_value(
        json!({"request_id":"d","todo_id":"t","base_version":1,"operation":{"type":"delete"}}),
    )
    .unwrap();
    let deleted = del.apply(Some(&t)).unwrap();
    assert!(deleted.deleted && deleted.deadline.is_none());
    assert!(m.apply(Some(&deleted)).is_err());
}

#[test]
fn controlled_reference_exact_point_inclusive_date_completion_and_overlap() {
    let mut c = table();
    for (id, d, completed) in [
        ("none", None, false),
        (
            "past",
            Some(json!({"type":"date","date":"2024-02-28"})),
            false,
        ),
        (
            "date",
            Some(json!({"type":"date","date":"2024-02-29"})),
            false,
        ),
        (
            "future",
            Some(json!({"type":"date","date":"2024-03-01"})),
            false,
        ),
        (
            "equal",
            Some(json!({"type":"instant","at":"2024-02-29T04:00:00.000000000Z","time_zone":"UTC"})),
            false,
        ),
        (
            "nano",
            Some(json!({"type":"instant","at":"2024-02-29T04:00:00.000000001Z","time_zone":"UTC"})),
            false,
        ),
        (
            "done",
            Some(json!({"type":"instant","at":"2024-02-29T04:00:00.000000000Z","time_zone":"UTC"})),
            true,
        ),
    ] {
        seed(&c, id, d, completed);
    }
    let at = "2024-02-29T04:00:00Z";
    assert_eq!(
        ids(&mut c, "overdue", "all", "Asia/Hong_Kong", at),
        ["past", "equal"]
    );
    assert_eq!(
        ids(&mut c, "today", "all", "Asia/Hong_Kong", at),
        ["date", "done", "equal", "nano"]
    );
    assert!(ids(&mut c, "overdue", "completed", "Asia/Hong_Kong", at).is_empty());
    assert_eq!(
        ids(&mut c, "today", "completed", "Asia/Hong_Kong", at),
        ["done"]
    );
    assert_eq!(
        ids(&mut c, "future", "all", "Asia/Hong_Kong", at),
        ["future"]
    );
    assert_eq!(ids(&mut c, "none", "all", "Asia/Hong_Kong", at), ["none"]);
    c.execute("UPDATE todos SET completed=1 WHERE id='equal'", [])
        .unwrap();
    assert_eq!(
        ids(&mut c, "overdue", "all", "Asia/Hong_Kong", at),
        ["past"]
    );
    c.execute("UPDATE todos SET completed=0 WHERE id='equal'", [])
        .unwrap();
    assert_eq!(
        ids(&mut c, "overdue", "all", "Asia/Hong_Kong", at),
        ["past", "equal"]
    );
    let before = c.total_changes();
    assert!(
        !ids(
            &mut c,
            "overdue",
            "all",
            "UTC",
            "2024-02-29T23:59:59.999999999Z"
        )
        .contains(&"date".to_owned())
    );
    assert!(
        ids(&mut c, "overdue", "all", "UTC", "2024-03-01T00:00:00Z").contains(&"date".to_owned())
    );
    assert_eq!(c.total_changes(), before);
}

#[test]
fn controlled_zone_midnight_year_and_dst_queries_share_the_same_instant() {
    let mut c = table();
    seed(
        &c,
        "date",
        Some(json!({"type":"date","date":"2026-12-31"})),
        false,
    );
    seed(
        &c,
        "point",
        Some(json!({"type":"instant","at":"2026-12-31T16:00:00.000000000Z","time_zone":"UTC"})),
        false,
    );
    let at = "2026-12-31T16:00:00Z";
    assert_eq!(ids(&mut c, "today", "all", "UTC", at), ["date", "point"]);
    assert_eq!(ids(&mut c, "today", "all", "Asia/Hong_Kong", at), ["point"]);
    assert_eq!(
        ids(&mut c, "overdue", "all", "Asia/Hong_Kong", at),
        ["date", "point"]
    );
    seed(
        &c,
        "fold-a",
        Some(
            json!({"type":"instant","at":"2026-11-01T05:30:00.000000000Z","time_zone":"America/New_York"}),
        ),
        false,
    );
    seed(
        &c,
        "fold-b",
        Some(
            json!({"type":"instant","at":"2026-11-01T06:30:00.000000000Z","time_zone":"America/New_York"}),
        ),
        false,
    );
    assert_eq!(
        ids(
            &mut c,
            "today",
            "all",
            "America/New_York",
            "2026-11-01T06:00:00Z"
        ),
        ["fold-a", "fold-b"]
    );
    assert_eq!(
        ids(
            &mut c,
            "overdue",
            "all",
            "America/New_York",
            "2026-11-01T06:00:00Z"
        ),
        ["fold-a"]
    );
}

#[test]
fn date_only_filters_do_not_require_an_instant_for_a_skipped_local_midnight() {
    let mut c = table();
    seed(
        &c,
        "today",
        Some(json!({"type":"date","date":"2018-11-04"})),
        false,
    );
    seed(
        &c,
        "future",
        Some(json!({"type":"date","date":"2018-11-05"})),
        false,
    );
    assert_eq!(
        ids(
            &mut c,
            "today",
            "all",
            "America/Sao_Paulo",
            "2018-11-04T12:00:00Z"
        ),
        ["today"]
    );
    assert_eq!(
        ids(
            &mut c,
            "future",
            "all",
            "America/Sao_Paulo",
            "2018-11-04T12:00:00Z"
        ),
        ["future"]
    );
    assert!(
        ids(
            &mut c,
            "overdue",
            "all",
            "America/Sao_Paulo",
            "2018-11-04T12:00:00Z"
        )
        .is_empty()
    );
}
