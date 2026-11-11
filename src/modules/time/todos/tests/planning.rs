//! Independent primary plans, interval rules and controlled-date projections.
use super::*;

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
