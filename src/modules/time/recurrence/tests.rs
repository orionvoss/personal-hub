use super::{
    queries::{instances, project_with_schedule, push_visible},
    *,
};
use crate::modules::time::{
    Search, dates,
    events::{EventData, EventTime},
};
use rusqlite::Connection;
use serde_json::json;

fn day(start: &str, end: &str) -> EventData {
    serde_json::from_value(
        json!({"title":"fixture","time":{"type":"all_day","start_date":start,"end_date":end}}),
    )
    .unwrap()
}
fn rule(frequency: Frequency, interval: u32, ending: Ending) -> Rule {
    Rule {
        frequency,
        interval,
        weekdays: vec![],
        ending,
    }
}
fn dates_of(event: &EventData, rule: &Rule, n: u32) -> Vec<String> {
    let s = Schedule::new(event, rule).unwrap();
    (0..n)
        .filter_map(|i| s.nominal(i).map(|d| d.to_string()))
        .collect()
}
#[test]
fn daily_interval_count_and_inclusive_until_count_the_start() {
    let event = day("2026-12-30", "2027-01-02");
    let count = rule(Frequency::Daily, 2, Ending::Count { count: 3 });
    assert_eq!(
        dates_of(&event, &count, 5),
        ["2026-12-30", "2027-01-01", "2027-01-03"]
    );
    let until = rule(
        Frequency::Daily,
        2,
        Ending::Until {
            date: "2027-01-03".into(),
        },
    );
    assert_eq!(
        dates_of(&event, &until, 5),
        ["2026-12-30", "2027-01-01", "2027-01-03"]
    );
    let s = Schedule::new(&event, &until).unwrap();
    assert!(
        s.event(2).unwrap().unwrap().time
            == EventTime::AllDay {
                start_date: "2027-01-03".into(),
                end_date: "2027-01-06".into()
            }
    );
}
#[test]
fn weekly_multiple_days_start_partial_week_and_every_n_weeks() {
    let mut event = day("2026-10-21", "2026-10-22"); // Wednesday
    let mut r = Rule {
        frequency: Frequency::Weekly,
        interval: 2,
        weekdays: vec![5, 1, 3],
        ending: Ending::Count { count: 6 },
    };
    normalize(&mut event, &mut r).unwrap();
    assert_eq!(r.weekdays, [1, 3, 5]);
    assert_eq!(
        dates_of(&event, &r, 8),
        [
            "2026-10-21",
            "2026-10-23",
            "2026-11-02",
            "2026-11-04",
            "2026-11-06",
            "2026-11-16"
        ]
    );
    r.weekdays = vec![1];
    assert!(normalize(&mut event, &mut r) == Err("recurrence_start_weekday_required"));
}
#[test]
fn month_end_and_leap_year_clamp_from_original_anchor_without_drift() {
    for original_day in [29, 30, 31] {
        let start = format!("2025-01-{original_day}");
        let end = dates::date(&start).unwrap().succ_opt().unwrap().to_string();
        let event = day(&start, &end);
        assert_eq!(
            dates_of(&event, &rule(Frequency::Monthly, 1, Ending::Never {}), 3),
            vec![
                start,
                "2025-02-28".into(),
                format!("2025-03-{original_day}")
            ]
        );
    }
    let event = day("2024-01-31", "2024-02-01");
    assert_eq!(
        dates_of(&event, &rule(Frequency::Monthly, 1, Ending::Never {}), 4),
        ["2024-01-31", "2024-02-29", "2024-03-31", "2024-04-30"]
    );
    let leap = day("2024-02-29", "2024-03-01");
    assert_eq!(
        dates_of(&leap, &rule(Frequency::Yearly, 1, Ending::Never {}), 5),
        [
            "2024-02-29",
            "2025-02-28",
            "2026-02-28",
            "2027-02-28",
            "2028-02-29"
        ]
    );
}
fn timed(start: &str, end: &str) -> EventData {
    let mut event:EventData=serde_json::from_value(json!({"title":"fixture","time":{"type":"timed","start_at":start,"end_at":end,"time_zone":"America/New_York"}})).unwrap();
    event.normalize().unwrap();
    event
}
#[test]
fn future_dst_gaps_consume_slots_folds_choose_earlier_and_duration_is_elapsed() {
    let event = timed(
        "2026-03-07T02:30:00.123456789-05:00",
        "2026-03-07T03:30:00.123456789-05:00",
    );
    let r = rule(Frequency::Daily, 1, Ending::Count { count: 3 });
    let s = Schedule::new(&event, &r).unwrap();
    assert!(s.event(1).unwrap().is_none());
    assert!(s.nominal(1).is_some());
    let EventTime::Timed {
        start_at, end_at, ..
    } = s.event(2).unwrap().unwrap().time
    else {
        panic!()
    };
    assert_eq!(start_at, "2026-03-09T06:30:00.123456789Z");
    assert_eq!(end_at, "2026-03-09T07:30:00.123456789Z");
    let event = timed("2026-10-31T01:30:00-04:00", "2026-10-31T03:30:00-04:00");
    let s = Schedule::new(&event, &r).unwrap();
    let EventTime::Timed {
        start_at, end_at, ..
    } = s.event(1).unwrap().unwrap().time
    else {
        panic!()
    };
    assert_eq!(start_at, "2026-11-01T05:30:00.000000000Z");
    assert_eq!(end_at, "2026-11-01T07:30:00.000000000Z");
    // Explicit late-fold DTSTART is preserved, unlike future default fold resolution.
    let event = timed("2026-11-01T01:30:00-05:00", "2026-11-01T02:30:00-05:00");
    let s = Schedule::new(&event, &r).unwrap();
    assert!(s.event(0).unwrap().unwrap() == event);
}
#[test]
fn far_window_seek_uses_slot_arithmetic_and_preserves_ordinal_identity() {
    let event = day("0001-01-01", "0001-01-02");
    let r = rule(Frequency::Daily, 1, Ending::Never {});
    let s = Schedule::new(&event, &r).unwrap();
    let target = dates::date("9998-12-30").unwrap();
    let pos = s.seek(target);
    assert!(pos > 3_000_000);
    assert_eq!(s.nominal(pos), Some(target));
    assert_eq!(s.seek(target), pos);
    assert_eq!(s.nominal(pos - 1), target.pred_opt());
    for frequency in [Frequency::Monthly, Frequency::Yearly] {
        let r = rule(frequency, 2, Ending::Never {});
        let s = Schedule::new(&event, &r).unwrap();
        let pos = s.seek(target);
        assert!(s.nominal(pos - 1).is_some_and(|d| d < target));
        assert!(s.nominal(pos).is_none_or(|d| d >= target));
    }
}
fn create() -> Series {
    let request = Mutation {
        request_id: "create".into(),
        series_id: "series".into(),
        base_version: 0,
        operation: Operation::Create {
            event: day("2026-10-25", "2026-10-26"),
            rule: rule(Frequency::Daily, 1, Ending::Count { count: 5 }),
        },
    };
    request.apply(None).unwrap()
}
#[test]
fn independent_exceptions_survive_metadata_edits_cancel_and_lock_schedule() {
    let initial = create();
    let mut edit = Mutation {
        request_id: "edit".into(),
        series_id: "series".into(),
        base_version: 1,
        operation: Operation::ReplaceInstance {
            position: 1,
            data: day("2027-01-01", "2027-01-03"),
        },
    };
    let moved = edit.apply(Some(&initial)).unwrap();
    assert!(moved.valid());
    edit.base_version = 2;
    edit.operation = Operation::CancelInstance { position: 2 };
    let cancelled = edit.apply(Some(&moved)).unwrap();
    let mut seed = cancelled.data.as_ref().unwrap().event.clone();
    seed.title = "changed".into();
    let r = cancelled.data.as_ref().unwrap().rule.clone();
    edit.base_version = 3;
    edit.operation = Operation::Replace {
        event: seed.clone(),
        rule: r.clone(),
    };
    let updated = edit.apply(Some(&cancelled)).unwrap();
    assert!(
        updated.data.as_ref().unwrap().exceptions == cancelled.data.as_ref().unwrap().exceptions
    );
    seed.time = day("2026-11-01", "2026-11-02").time;
    edit.base_version = 4;
    edit.operation = Operation::Replace {
        event: seed,
        rule: r,
    };
    assert!(edit.apply(Some(&updated)) == Err("series_schedule_locked"));
    edit.operation = Operation::ReplaceInstance {
        position: 2,
        data: day("2026-10-27", "2026-10-28"),
    };
    assert!(edit.apply(Some(&updated)) == Err("instance_cancelled"));
    edit.operation = Operation::Delete {};
    let deleted = edit.apply(Some(&updated)).unwrap();
    assert!(deleted.valid() && deleted.deleted && deleted.data.is_none());
    edit.base_version = 5;
    assert!(edit.apply(Some(&deleted)) == Err("series_deleted"));
}
#[test]
fn strict_rules_bounds_durations_and_unknown_rule_parts_are_rejected() {
    let event = day("2026-10-25", "2026-10-26");
    for (interval, ending, code) in [
        (0, Ending::Never {}, "invalid_recurrence_interval"),
        (1001, Ending::Never {}, "invalid_recurrence_interval"),
        (1, Ending::Count { count: 0 }, "invalid_recurrence_count"),
        (
            1,
            Ending::Count { count: 1_000_001 },
            "invalid_recurrence_count",
        ),
        (
            1,
            Ending::Until {
                date: "2026-10-24".into(),
            },
            "invalid_recurrence_until",
        ),
    ] {
        let mut event = event.clone();
        let mut r = rule(Frequency::Daily, interval, ending);
        assert!(normalize(&mut event, &mut r) == Err(code));
    }
    let mut event = day("2026-01-01", "2028-01-01");
    let mut r = rule(Frequency::Yearly, 1, Ending::Never {});
    assert!(normalize(&mut event, &mut r) == Err("invalid_recurrence_duration"));
    assert!(serde_json::from_value::<Rule>(json!({"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"never"},"rrule":"FREQ=HOURLY"})).is_err());
}

#[test]
fn exception_count_and_aggregate_bytes_have_explicit_transactional_limits() {
    let mut current = create();
    current.data.as_mut().unwrap().rule.ending = Ending::Count { count: 1000 };
    for position in 0..256 {
        let m = Mutation {
            request_id: format!("cancel-{position}"),
            series_id: "series".into(),
            base_version: current.version,
            operation: Operation::CancelInstance { position },
        };
        current = m.apply(Some(&current)).unwrap();
    }
    assert!(current.valid());
    let m = Mutation {
        request_id: "too-many".into(),
        series_id: "series".into(),
        base_version: current.version,
        operation: Operation::CancelInstance { position: 256 },
    };
    assert!(m.apply(Some(&current)) == Err("recurrence_exception_limit"));
    let mut current = create();
    current.data.as_mut().unwrap().rule.ending = Ending::Count { count: 1000 };
    let mut large = day("2026-10-25", "2026-10-26");
    large.description = Some("x".repeat(8192));
    large.location = Some("y".repeat(1024));
    let mut limit_at = 0;
    for position in 0..256 {
        let m = Mutation {
            request_id: format!("large-{position}"),
            series_id: "series".into(),
            base_version: current.version,
            operation: Operation::ReplaceInstance {
                position,
                data: large.clone(),
            },
        };
        match m.apply(Some(&current)) {
            Ok(next) => current = next,
            Err(code) => {
                assert_eq!(code, "recurrence_exception_limit");
                limit_at = position;
                break;
            }
        }
    }
    assert!(limit_at > 1 && limit_at < 256 && current.valid());
}

#[test]
fn restoration_is_explicit_keeps_other_exceptions_and_legacy_canonical_bytes() {
    let old: Mutation = serde_json::from_value(
        json!({"request_id":"cancel","series_id":"one","base_version":1,
        "operation":{"type":"cancel_instance","position":0}}),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_string(&old).unwrap(),
        r#"{"request_id":"cancel","series_id":"one","base_version":1,"operation":{"type":"cancel_instance","position":0}}"#
    );
    let create = Mutation {
        request_id: "create".into(),
        series_id: "one".into(),
        base_version: 0,
        operation: Operation::Create {
            event: day("2026-10-25", "2026-10-26"),
            rule: rule(Frequency::Daily, 1, Ending::Count { count: 3 }),
        },
    };
    let initial = create.apply(None).unwrap();
    let cancelled = old.apply(Some(&initial)).unwrap();
    let request = Mutation {
        request_id: "restore".into(),
        series_id: "one".into(),
        base_version: 2,
        operation: Operation::RestoreInstance { position: 0 },
    };
    let restored = request.apply(Some(&cancelled)).unwrap();
    assert_eq!(restored.id, initial.id);
    assert_eq!(restored.version, 3);
    assert!(restored.data == initial.data);
    let duplicate = Mutation {
        base_version: 3,
        ..request.clone()
    };
    assert!(duplicate.apply(Some(&restored)) == Err("exception_not_found"));
    assert!(request.apply(Some(&restored)) == Err("version_conflict"));
    let gone = Mutation {
        operation: Operation::Delete {},
        base_version: 3,
        ..request.clone()
    }
    .apply(Some(&restored))
    .unwrap();
    assert!(request.apply(Some(&gone)) == Err("series_deleted"));
    assert_eq!(
        serde_json::to_string(&request).unwrap(),
        r#"{"request_id":"restore","series_id":"one","base_version":2,"operation":{"type":"restore_instance","position":0}}"#
    );
}
#[test]
fn restore_a_valid_exception_at_a_default_dst_gap_removes_it_without_inventing_an_instance() {
    let event:EventData=serde_json::from_value(json!({"title":"gap",
        "time":{"type":"timed","start_at":"2026-03-07T07:30:00.123456789Z","end_at":"2026-03-07T08:30:00.123456789Z","time_zone":"America/New_York"}})).unwrap();
    let r = rule(Frequency::Daily, 1, Ending::Count { count: 3 });
    let current = Series {
        id: "gap".into(),
        version: 2,
        deleted: false,
        data: Some(SeriesData {
            event: event.clone(),
            rule: r.clone(),
            exceptions: vec![Exception {
                position: 1,
                cancelled: false,
                data: Some(event.clone()),
            }],
        }),
    };
    assert!(current.valid());
    let request = Mutation {
        request_id: "restore".into(),
        series_id: "gap".into(),
        base_version: 2,
        operation: Operation::RestoreInstance { position: 1 },
    };
    let next = request.apply(Some(&current)).unwrap();
    assert!(next.data.as_ref().unwrap().exceptions.is_empty());
    assert!(
        Schedule::new(&event, &r)
            .unwrap()
            .event(1)
            .unwrap()
            .is_none()
    );
    assert!(next.valid());
}

#[test]
fn time_query_window_reuses_schedule_across_dst_gap_cancelled_and_moved_slots() {
    let event: EventData = serde_json::from_value(json!({
        "title":"Synthetic DST series",
        "time":{"type":"timed","start_at":"2026-03-07T07:30:00.000000000Z","end_at":"2026-03-07T08:30:00.000000000Z","time_zone":"America/New_York"}
    })).unwrap();
    let mut moved = event.clone();
    moved.title = "Moved final slot".into();
    moved.time = EventTime::Timed {
        start_at: "2026-03-07T15:00:00.000000000Z".into(),
        end_at: "2026-03-07T16:00:00.000000000Z".into(),
        time_zone: "America/New_York".into(),
    };
    let series = Series {
        id: "measured-series".into(),
        version: 2,
        deleted: false,
        data: Some(SeriesData {
            event,
            rule: Rule {
                frequency: Frequency::Daily,
                interval: 1,
                weekdays: vec![],
                ending: Ending::Count { count: 5 },
            },
            exceptions: vec![
                Exception {
                    position: 2,
                    cancelled: true,
                    data: None,
                },
                Exception {
                    position: 4,
                    cancelled: false,
                    data: Some(moved),
                },
            ],
        }),
    };
    assert!(series.valid());
    let mut c = Connection::open_in_memory().unwrap();
    c.execute_batch(
        "CREATE TABLE calendar_series(id TEXT,version INTEGER,deleted INTEGER,data TEXT)",
    )
    .unwrap();
    c.execute(
        "INSERT INTO calendar_series VALUES(?1,?2,0,?3)",
        (
            &series.id,
            series.version,
            serde_json::to_string(&series.data).unwrap(),
        ),
    )
    .unwrap();
    let (start, end) = ("2026-03-07", "2026-03-11");
    let (from, until) = (
        "2026-03-07T05:00:00.000000000Z",
        "2026-03-11T04:00:00.000000000Z",
    );
    let upper = dates::instant(until).unwrap();
    let search = Search::new(None).unwrap();
    let data = series.data.as_ref().unwrap();
    take_construction_count();
    // The former window built one schedule to seek, then rebuilt it for each
    // projected position: regular slots 0,1,3 and the moved exception at 4.
    let _seek_schedule = Schedule::new(&data.event, &data.rule).unwrap();
    let mut legacy = Vec::new();
    for position in [0, 1, 3, 4] {
        let rebuilt = Schedule::new(&data.event, &data.rule).unwrap();
        let instance = project_with_schedule(&series, &rebuilt, position, Some(upper))
            .unwrap_or_else(|_| panic!("valid synthetic instance"));
        push_visible(&mut legacy, instance, start, end, from, until, &search)
            .unwrap_or_else(|_| panic!("valid synthetic window"));
    }
    let old_constructions = take_construction_count();
    let tx = c.transaction().unwrap();
    let actual = instances(&tx, start, end, from, until, &search)
        .unwrap_or_else(|_| panic!("valid synthetic window"));
    let new_constructions = take_construction_count();
    assert_eq!(actual, legacy);
    assert_eq!(
        actual
            .iter()
            .map(|v| v["position"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [0, 3, 4]
    );
    assert_eq!(
        actual[1]["data"]["time"]["start_at"],
        "2026-03-10T06:30:00.000000000Z"
    );
    assert_eq!((old_constructions, new_constructions), (5, 1));
    eprintln!(
        "same DST/cancel/move window: Schedule constructions={old_constructions} -> {new_constructions}; identical full output, 3 visible slots"
    );
}
