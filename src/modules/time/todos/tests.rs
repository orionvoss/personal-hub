use super::*;
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde_json::{Value, json};

fn table() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("CREATE TABLE todos(id TEXT PRIMARY KEY,version INTEGER,deleted INTEGER,title TEXT,completed INTEGER,deadline TEXT,plan TEXT,relations TEXT,extra_plans TEXT,completed_at TEXT,source TEXT,skipped INTEGER)").unwrap();
    c
}
fn seed(c: &Connection, id: &str, deadline: Option<Value>, completed: bool) {
    c.execute(
        "INSERT INTO todos(id,version,deleted,title,completed,deadline) VALUES(?1,1,0,'test',?2,?3)",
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

#[test]
fn planning_golden_schema_eight_operations_snapshots_and_receipt_shapes_are_unchanged() {
    for original in [
        r#"{"request_id":"key","todo_id":"t","base_version":0,"operation":{"type":"create_with_deadline","title":"test","deadline":{"type":"date","date":"2026-10-26"}}}"#,
        r#"{"request_id":"key","todo_id":"t","base_version":1,"operation":{"type":"set_deadline","deadline":null}}"#,
        r#"{"request_id":"key","todo_id":"t","base_version":1,"operation":{"type":"set_deadline","deadline":{"type":"instant","at":"2026-10-26T10:00:00.123456789Z","time_zone":"UTC"}}}"#,
        r#"{"request_id":"key","todo_id":"t","base_version":1,"operation":{"type":"set_details","title":"test","deadline":null,"completed":false}}"#,
        r#"{"request_id":"key","todo_id":"t","base_version":1,"operation":{"type":"set_details","title":"test","deadline":{"type":"date","date":"2026-10-26"},"completed":true}}"#,
    ] {
        let m: Mutation = serde_json::from_str(original).unwrap();
        assert!(m.valid() && !m.planning());
        assert_eq!(serde_json::to_string(&m).unwrap(), original);
    }
    for original in [
        r#"{"id":"t","version":2,"deleted":false,"title":"test","completed":true,"deadline":{"type":"date","date":"2026-10-26"}}"#,
        r#"{"id":"t","version":3,"deleted":true,"title":null,"completed":null}"#,
    ] {
        let todo: Todo = serde_json::from_str(original).unwrap();
        assert_eq!(serde_json::to_string(&todo).unwrap(), original);
    }
}
#[test]
fn planning_transitions_preserve_independent_authority_and_old_details_never_clear_plan() {
    let mut m: Mutation = serde_json::from_value(json!({"request_id":"c","todo_id":"t","base_version":0,
        "operation":{"type":"create_with_plan","title":"test","deadline":{"type":"date","date":"2024-02-28"},
        "plan":{"start_at":"2024-02-29T23:00:00.123456789+08:00","end_at":"2024-03-01T02:00:00.987654321+08:00","time_zone":"Asia/Hong_Kong"}}})).unwrap();
    m.normalize().unwrap();
    let original = m.apply(None).unwrap();
    assert_eq!(
        original.plan.as_ref().unwrap().start_at,
        "2024-02-29T15:00:00.123456789Z"
    );
    for op in [
        json!({"type":"set_title","title":"changed"}),
        json!({"type":"set_completed","completed":true}),
        json!({"type":"set_deadline","deadline":null}),
        json!({"type":"set_details","title":"old client","deadline":null,"completed":true}),
    ] {
        let mutation: Mutation = serde_json::from_value(
            json!({"request_id":"u","todo_id":"t","base_version":1,"operation":op}),
        )
        .unwrap();
        assert_eq!(mutation.apply(Some(&original)).unwrap().plan, original.plan);
    }
    for op in [
        json!({"type":"set_plan","plan":null}),
        json!({"type":"set_planned_details","title":"full","deadline":{"type":"date","date":"2024-02-28"},"completed":true,"plan":null}),
    ] {
        let mutation: Mutation = serde_json::from_value(
            json!({"request_id":"u","todo_id":"t","base_version":1,"operation":op}),
        )
        .unwrap();
        let next = mutation.apply(Some(&original)).unwrap();
        assert!(next.plan.is_none());
        assert_eq!(next.deadline, original.deadline);
    }
    let deleted: Mutation = serde_json::from_value(
        json!({"request_id":"d","todo_id":"t","base_version":1,"operation":{"type":"delete"}}),
    )
    .unwrap();
    let t = deleted.apply(Some(&original)).unwrap();
    assert!(t.plan.is_none() && t.deadline.is_none() && t.title.is_none() && t.completed.is_none());
    assert!(m.apply(Some(&t)).is_err());
}
#[test]
fn planning_interval_uses_real_utc_order_not_local_order_or_recurrence_limits() {
    for (start, end, valid) in [
        (
            "2026-11-01T01:50:00-04:00",
            "2026-11-01T01:10:00-05:00",
            true,
        ),
        (
            "2026-11-01T01:10:00-05:00",
            "2026-11-01T01:50:00-04:00",
            false,
        ),
        (
            "2026-12-31T23:59:59.999999998Z",
            "2026-12-31T23:59:59.999999999Z",
            true,
        ),
        (
            "2026-12-31T23:59:59.999999999Z",
            "2026-12-31T23:59:59.999999999Z",
            false,
        ),
        ("2024-02-29T00:00:00Z", "2028-03-01T00:00:00Z", true),
        ("2025-02-29T00:00:00Z", "2025-03-01T00:00:00Z", false),
        (
            "2026-01-01T00:00:00.0000000001Z",
            "2026-01-02T00:00:00Z",
            false,
        ),
    ] {
        let mut plan = Plan {
            start_at: start.into(),
            end_at: end.into(),
            time_zone: "America/New_York".into(),
        };
        assert_eq!(plan.normalize().is_ok(), valid);
        if valid {
            assert!(plan.valid());
        }
    }
}
fn plan_ids(c: &mut Connection, value: Value, at: &str) -> (Vec<String>, Value) {
    let tx = c.transaction().unwrap();
    let reply = queries::list_at(
        &tx,
        serde_json::from_value(value).unwrap(),
        at.parse().unwrap(),
    )
    .ok()
    .unwrap();
    (
        reply.body["todos"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["id"].as_str().unwrap().to_owned())
            .collect(),
        reply.body["reference"].clone(),
    )
}
#[test]
fn planning_controlled_today_overlap_combination_reference_and_binary_order() {
    let mut c = table();
    for (id, start, end, due, done) in [
        (
            "left",
            "2024-02-28T20:00:00.000000000Z",
            "2024-02-29T00:00:00.000000000Z",
            None,
            false,
        ),
        (
            "into",
            "2024-02-28T23:59:59.999999999Z",
            "2024-02-29T00:00:00.000000001Z",
            None,
            false,
        ),
        (
            "z",
            "2024-02-29T01:00:00.000000000Z",
            "2024-02-29T02:00:00.000000000Z",
            Some(json!({"type":"date","date":"2024-02-28"})),
            false,
        ),
        (
            "A",
            "2024-02-29T01:00:00.000000000Z",
            "2024-02-29T02:00:00.000000000Z",
            None,
            true,
        ),
        (
            "a",
            "2024-02-29T01:00:00.000000000Z",
            "2024-02-29T02:00:00.000000000Z",
            None,
            false,
        ),
        (
            "right",
            "2024-03-01T00:00:00.000000000Z",
            "2024-03-01T00:00:00.000000001Z",
            None,
            false,
        ),
    ] {
        seed(&c, id, due, done);
        c.execute(
            "UPDATE todos SET plan=?1 WHERE id=?2",
            (
                format!(r#"{{"start_at":"{start}","end_at":"{end}","time_zone":"UTC"}}"#),
                id,
            ),
        )
        .unwrap();
    }
    seed(
        &c,
        "unplanned",
        Some(json!({"type":"date","date":"2024-02-29"})),
        false,
    );
    let as_of = "2024-02-29T22:00:00.123456789Z";
    let before = c.total_changes();
    let (found, reference) = plan_ids(&mut c, json!({"plan":"today","time_zone":"UTC"}), as_of);
    assert_eq!(found, ["into", "A", "a", "z"]);
    assert_eq!(
        reference,
        json!({"as_of":as_of,"today":"2024-02-29","time_zone":"UTC"})
    );
    assert_eq!(
        plan_ids(
            &mut c,
            json!({"plan":"today","due":"overdue","status":"incomplete","time_zone":"UTC"}),
            as_of
        )
        .0,
        ["z"]
    );
    assert_eq!(
        plan_ids(
            &mut c,
            json!({"plan":"today","due":"none","status":"completed","time_zone":"UTC"}),
            as_of
        )
        .0,
        ["A"]
    );
    assert_eq!(
        plan_ids(
            &mut c,
            json!({"plan":"none","due":"today","time_zone":"UTC"}),
            as_of
        )
        .0,
        ["unplanned"]
    );
    assert_eq!(
        plan_ids(
            &mut c,
            json!({"plan":"today","time_zone":"UTC"}),
            "2024-03-01T00:00:00Z"
        )
        .0,
        ["right"]
    );
    assert!(
        plan_ids(
            &mut c,
            json!({"plan":"none","time_zone":"UTC"}),
            "2024-03-01T00:00:00Z"
        )
        .0
        .iter()
        .all(|id| id == "unplanned")
    );
    assert_eq!(c.total_changes(), before);
}
#[test]
fn planning_controlled_display_zone_leap_year_dst_days_and_midnight_rejection() {
    let mut c = table();
    seed(&c, "p", None, false);
    for (start, end, as_of, zone, expected) in [
        (
            "2026-12-31T15:59:59.999999999Z",
            "2026-12-31T16:00:00.000000001Z",
            "2026-12-31T16:30:00Z",
            "Asia/Hong_Kong",
            true,
        ),
        (
            "2026-03-08T04:00:00.000000000Z",
            "2026-03-08T05:00:00.000000000Z",
            "2026-03-08T18:00:00Z",
            "America/New_York",
            false,
        ),
        (
            "2026-03-09T03:59:59.999999999Z",
            "2026-03-09T04:00:00.000000000Z",
            "2026-03-08T18:00:00Z",
            "America/New_York",
            true,
        ),
        (
            "2026-11-02T04:59:59.999999999Z",
            "2026-11-02T05:00:00.000000000Z",
            "2026-11-01T18:00:00Z",
            "America/New_York",
            true,
        ),
        (
            "2024-02-29T23:59:59.999999999Z",
            "2024-03-01T00:00:00.000000000Z",
            "2024-02-29T12:00:00Z",
            "UTC",
            true,
        ),
    ] {
        c.execute(
            "UPDATE todos SET plan=?1 WHERE id='p'",
            [format!(
                r#"{{"start_at":"{start}","end_at":"{end}","time_zone":"UTC"}}"#
            )],
        )
        .unwrap();
        assert_eq!(
            !plan_ids(&mut c, json!({"plan":"today","time_zone":zone}), as_of)
                .0
                .is_empty(),
            expected
        );
    }
    let tx = c.transaction().unwrap();
    assert!(
        queries::list_at(
            &tx,
            serde_json::from_value(json!({"plan":"today","time_zone":"America/Sao_Paulo"}))
                .unwrap(),
            "2018-11-04T12:00:00Z".parse().unwrap()
        )
        .is_err()
    );
}

#[test]
fn execution_details_validate_and_preserve_legacy_mutations_without_inventing_completion_time() {
    let plan = json!({"start_at":"2026-11-10T09:00:00+08:00","end_at":"2026-11-10T10:00:00+08:00","time_zone":"Asia/Hong_Kong"});
    let extra = json!({"start_at":"2026-11-11T09:00:00Z","end_at":"2026-11-11T10:00:00Z","time_zone":"UTC"});
    let operation = json!({"type":"create_scheduled","title":"work","deadline":{"type":"date","date":"2026-11-12"},"plan":plan,"extra_plans":[extra],"completed":true,"completed_at":"2026-11-11T10:01:00.123456789+08:00","relations":null});
    let parse = |operation: Value, base_version| -> Mutation {
        serde_json::from_value(json!({"request_id":"execution","todo_id":"t","base_version":base_version,"operation":operation})).unwrap()
    };
    let mut create = parse(operation.clone(), 0);
    create.normalize().unwrap();
    let original = create.apply(None).unwrap();
    assert!(original.valid_execution());
    assert_eq!(original.extra_plans.len(), 1);
    assert_eq!(
        original.completed_at.as_deref(),
        Some("2026-11-11T02:01:00.123456789Z")
    );
    for op in [
        json!({"type":"set_title","title":"renamed"}),
        json!({"type":"set_completed","completed":true}),
    ] {
        let updated = parse(op, 1).apply(Some(&original)).unwrap();
        assert_eq!(updated.extra_plans, original.extra_plans);
        assert_eq!(updated.completed_at, original.completed_at);
    }
    let cleared = parse(json!({"type":"set_plan","plan":null}), 1)
        .apply(Some(&original))
        .unwrap();
    assert!(cleared.plan.is_none() && cleared.extra_plans.is_empty());
    assert_eq!(cleared.completed_at, original.completed_at);
    assert_eq!(cleared.deadline, original.deadline);
    let reopened = parse(json!({"type":"set_completed","completed":false}), 1)
        .apply(Some(&original))
        .unwrap();
    assert!(reopened.completed_at.is_none());
    assert_eq!(reopened.extra_plans, original.extra_plans);
    let completed_again = parse(json!({"type":"set_completed","completed":true}), 2)
        .apply(Some(&reopened))
        .unwrap();
    assert!(completed_again.completed_at.is_none());
    let deleted = parse(json!({"type":"delete"}), 1)
        .apply(Some(&original))
        .unwrap();
    assert!(
        deleted.extra_plans.is_empty()
            && deleted.completed_at.is_none()
            && deleted.valid_execution()
    );
    for (field, value) in [
        ("plan", Value::Null),
        ("completed", json!(false)),
        ("completed_at", json!("2026-11-11T10:01:00.1234567890Z")),
        ("extra_plans", json!(vec![extra.clone(); 32])),
    ] {
        let mut invalid = operation.clone();
        invalid[field] = value;
        assert!(parse(invalid, 0).normalize().is_err());
    }
    let mut bounded = operation;
    bounded["extra_plans"] = json!(vec![extra; 31]);
    assert!(parse(bounded, 0).normalize().is_ok());
    assert!(parse(json!({"type":"create_scheduled","title":"legacy completed","deadline":null,"plan":null,"extra_plans":[],"completed":true,"completed_at":null,"relations":null}), 0).normalize().is_ok());
}

#[test]
fn execution_queries_find_additional_slots_once_and_calendar_projects_each_matching_slot() {
    let mut c = table();
    seed(&c, "multi", None, false);
    seed(&c, "single", None, false);
    let plan = |day: &str, hour: &str| json!({"start_at":format!("2026-11-{day}T{hour}:00:00.000000000Z"),"end_at":format!("2026-11-{day}T{hour}:30:00.000000000Z"),"time_zone":"UTC"});
    let primary = plan("09", "09");
    let extras = json!([plan("10", "09"), plan("10", "11"), plan("11", "09")]);
    c.execute(
        "UPDATE todos SET plan=?1,extra_plans=?2 WHERE id='multi'",
        (primary.to_string(), extras.to_string()),
    )
    .unwrap();
    c.execute(
        "UPDATE todos SET plan=?1 WHERE id='single'",
        [plan("10", "10").to_string()],
    )
    .unwrap();
    assert_eq!(
        plan_ids(
            &mut c,
            json!({"plan":"today","time_zone":"UTC"}),
            "2026-11-10T12:00:00Z"
        )
        .0,
        ["multi", "single"]
    );
    let tx = c.transaction().unwrap();
    let projections = queries::plan_range(
        &tx,
        "2026-11-10T00:00:00.000000000Z",
        "2026-11-11T00:00:00.000000000Z",
        &crate::modules::time::search::Search::new(None).unwrap(),
    )
    .unwrap_or_else(|_| panic!("valid plan range"));
    assert_eq!(projections.len(), 3);
    assert_eq!(
        projections
            .iter()
            .map(|p| (p["id"].as_str().unwrap(), p["plan_index"].as_u64().unwrap()))
            .collect::<Vec<_>>(),
        [("multi", 1), ("single", 0), ("multi", 2)]
    );
    assert_eq!(projections[0]["plan"], primary);
    assert_eq!(projections[0]["extra_plans"], extras);
    assert_eq!(projections[0]["execution_plan"], extras[0]);
}

#[test]
fn recurring_full_decision_explicitly_replaces_skipped_without_changing_source() {
    let id = super::super::todo_series::occurrence_id("series", "2026-11-10");
    let remote: Todo = serde_json::from_value(json!({
        "id":id,"version":2,"deleted":false,"title":"base","completed":false,
        "source":{"series_id":"series","nominal_date":"2026-11-10","series_version":1},"skipped":true
    })).unwrap();
    let full = json!({"type":"set_recurring_details","title":"local title","deadline":null,"plan":null,"extra_plans":[],"completed":false,"completed_at":null,"relations":null,"skipped":false});
    let parse = |operation: Value| -> Mutation {
        serde_json::from_value(
            json!({"request_id":"decision","todo_id":id,"base_version":2,"operation":operation}),
        )
        .unwrap()
    };
    let mut decision = parse(full.clone());
    decision.normalize().unwrap();
    assert!(
        decision.recurring() && decision.scheduled() && decision.organized() && !decision.legacy()
    );
    let chosen = decision.apply(Some(&remote)).unwrap();
    assert!(!chosen.skipped);
    assert_eq!(chosen.title.as_deref(), Some("local title"));
    assert_eq!(chosen.source, remote.source);
    assert!(chosen.valid_recurrence());
    let mut legacy = full.clone();
    legacy["type"] = json!("set_scheduled_details");
    legacy.as_object_mut().unwrap().remove("skipped");
    assert!(parse(legacy).apply(Some(&remote)).unwrap().skipped);
    let mut invalid = full.clone();
    invalid["skipped"] = json!(true);
    invalid["completed"] = json!(true);
    assert_eq!(parse(invalid.clone()).normalize(), Err("todo_skipped"));
    assert_eq!(
        parse(invalid).apply(Some(&remote)).unwrap_err(),
        "todo_skipped"
    );
    let mut ordinary = remote.clone();
    ordinary.source = None;
    ordinary.skipped = false;
    assert_eq!(
        decision.apply(Some(&ordinary)).unwrap_err(),
        "todo_not_recurring"
    );
    let mut complete = full;
    complete["completed"] = json!(true);
    complete["completed_at"] = json!("2026-11-10T14:00:00.000000001Z");
    let chosen = parse(complete).apply(Some(&remote)).unwrap();
    assert!(!chosen.skipped && chosen.completed == Some(true));
    assert_eq!(
        chosen.completed_at.as_deref(),
        Some("2026-11-10T14:00:00.000000001Z")
    );
    assert_eq!(chosen.source, remote.source);
}
