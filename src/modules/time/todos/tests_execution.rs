//! Extra execution slots, completion timestamps, and recurring list filter tests.
use super::tests::{plan_ids, seed, table};
use super::{queries, *};
use crate::modules::time::{Search, todo_series};
use serde_json::{Value, json};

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
        "2026-11-10",
        "2026-11-11",
        "2026-11-10T00:00:00.000000000Z",
        "2026-11-11T00:00:00.000000000Z",
        &Search::new(None).unwrap(),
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
    let id = todo_series::occurrence_id("series", "2026-11-10");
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

#[test]
fn filtered_recurring_lists_bound_expansion_to_visible_dates_and_states() {
    let mut c = table();
    c.execute_batch("CREATE TABLE todo_series(id TEXT,version INTEGER,deleted INTEGER,data TEXT)")
        .unwrap();
    for index in 0..30 {
        let data = json!({"start_date":"2026-01-01","rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"never"}},"title":"daily","relations":null,"ended_on":null});
        c.execute(
            "INSERT INTO todo_series VALUES(?1,1,0,?2)",
            (format!("series-{index:03}"), data.to_string()),
        )
        .unwrap();
    }
    seed(&c, "completed", None, true);
    let materialized = todo_series::occurrence_id("series-000", "2026-06-15");
    seed(
        &c,
        &materialized,
        Some(json!({"type":"date","date":"2026-06-15"})),
        false,
    );
    c.execute(
        "UPDATE todos SET source=?1 WHERE id=?2",
        (
            json!({"series_id":"series-000","nominal_date":"2026-06-15","series_version":1})
                .to_string(),
            &materialized,
        ),
    )
    .unwrap();
    let cases = [
        (
            json!({"due":"today","time_zone":"Asia/Hong_Kong"}),
            "2026-06-14T17:00:00Z",
            29,
            1,
        ),
        (json!({"status":"completed"}), "2026-06-15T12:00:00Z", 0, 1),
        (json!({"status":"skipped"}), "2026-06-15T12:00:00Z", 0, 0),
        (json!({"plan":"today"}), "2026-06-15T12:00:00Z", 0, 0),
        (json!({"due":"none"}), "2026-06-15T12:00:00Z", 0, 1),
        (json!({"due":"today"}), "2026-06-15T12:00:00Z", 29, 1),
        (json!({"due":"overdue"}), "2026-01-02T12:00:00Z", 30, 0),
        (json!({"due":"future"}), "2026-12-30T12:00:00Z", 30, 0),
        (json!({"due":"today"}), "2027-01-01T12:00:00Z", 0, 0),
        (json!({"due":"overdue"}), "2026-01-01T12:00:00Z", 0, 0),
        (json!({"due":"future"}), "2026-12-31T12:00:00Z", 0, 0),
    ];
    for (mut query, at, virtual_count, todo_count) in cases {
        query["include_recurring"] = json!(true);
        query["start_date"] = json!("2026-01-01");
        query["end_date"] = json!("2027-01-01");
        if query.get("time_zone").is_none() {
            query["time_zone"] = json!("UTC");
        }
        let tx = c.transaction().unwrap();
        let result = queries::list_at(
            &tx,
            serde_json::from_value(query.clone()).unwrap(),
            at.parse().unwrap(),
        );
        assert!(
            result.is_ok(),
            "Filtered list must not expand excluded occurrences: {query}"
        );
        let body = result.ok().unwrap().body;
        assert_eq!(
            body["occurrences"].as_array().unwrap().len(),
            virtual_count,
            "{query}"
        );
        assert_eq!(
            body["todos"].as_array().unwrap().len(),
            todo_count,
            "{query}"
        );
    }
    // Status-only callers retain the legacy shape without a clock reference.
    {
        let query = json!({"status":"completed","include_recurring":true,"start_date":"2026-01-01","end_date":"2027-01-01"});
        let tx = c.transaction().unwrap();
        let body = queries::list_at(
            &tx,
            serde_json::from_value(query).unwrap(),
            "2026-06-15T12:00:00Z".parse().unwrap(),
        )
        .ok()
        .unwrap()
        .body;
        assert_eq!(body["todos"][0]["id"], "completed");
        assert_eq!(body["occurrences"], json!([]));
        assert!(body.get("reference").is_none());
    }
    // A genuinely broad window still keeps the original response-size guard.
    {
        let query =
            json!({"include_recurring":true,"start_date":"2026-01-01","end_date":"2027-01-01"});
        let tx = c.transaction().unwrap();
        assert!(
            queries::list_at(
                &tx,
                serde_json::from_value(query).unwrap(),
                "2026-06-15T12:00:00Z".parse().unwrap()
            )
            .is_err()
        );
    }
    for (start, end) in [
        ("2026-01-01", "2027-01-03"),
        ("invalid", "2027-01-01"),
        ("2026-01-01", "2026-01-01"),
    ] {
        let query = json!({"status":"completed","include_recurring":true,"start_date":start,"end_date":end});
        let tx = c.transaction().unwrap();
        assert!(
            queries::list_at(
                &tx,
                serde_json::from_value(query).unwrap(),
                "2026-01-01T12:00:00Z".parse().unwrap()
            )
            .is_err()
        );
    }
}

#[test]
fn all_day_task_follows_civil_date_without_changing_deadline() {
    let mut c = table();
    seed(
        &c,
        "day",
        Some(json!({"type":"date","date":"2026-11-12"})),
        false,
    );
    c.execute(
        "UPDATE todos SET plan=?1 WHERE id='day'",
        [json!({"date":"2026-11-10"}).to_string()],
    )
    .unwrap();
    let now = "2026-11-10T02:00:00Z";
    assert_eq!(
        plan_ids(
            &mut c,
            json!({"plan":"today","due":"future","time_zone":"Asia/Hong_Kong"}),
            now
        )
        .0,
        ["day"]
    );
    assert!(
        plan_ids(
            &mut c,
            json!({"plan":"today","time_zone":"America/New_York"}),
            now
        )
        .0
        .is_empty()
    );
    let tx = c.transaction().unwrap();
    let result = queries::plan_range(
        &tx,
        "2026-11-10",
        "2026-11-11",
        "2026-11-10T05:00:00.000000000Z",
        "2026-11-11T05:00:00.000000000Z",
        &Search::new(None).unwrap(),
    )
    .unwrap_or_else(|_| panic!("all-day plan"));
    assert_eq!(result[0]["execution_plan"], json!({"date":"2026-11-10"}));
    assert_eq!(result[0]["deadline"]["date"], "2026-11-12");
}
