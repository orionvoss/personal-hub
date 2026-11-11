//! Extra execution slots, completion timestamps and recurring-instance decisions.
use super::*;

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
    let id = crate::modules::time::todo_series::occurrence_id("series", "2026-11-10");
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
