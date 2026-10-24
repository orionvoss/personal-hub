use super::{dates, events::*};
use chrono::NaiveDate;
use serde_json::json;
#[test]
fn strict_dates_leap_days_and_rfc3339_precision_are_normalized_without_os_time() {
    for s in ["2024-02-29", "2000-02-29", "0001-01-01", "9999-12-31"] {
        assert!(dates::date(s).is_ok());
    }
    for s in [
        "2026-02-29",
        "1900-02-29",
        "2026-13-01",
        "2026-04-31",
        "2026-1-01",
        "0000-01-01",
        "2026-01-01 ",
        "bad",
        "🦀",
    ] {
        assert!(dates::date(s).is_err());
    }
    let a = dates::instant("2026-10-24T09:30:00.123456789+08:00").unwrap();
    assert_eq!(dates::utc(a), "2026-10-24T01:30:00.123456789Z");
    for s in [
        "2026-10-24T09:00:00",
        "2026-10-24T09:00:00-00:00",
        "2026-10-24T09:00:60Z",
        "2026-10-24T09:00:00.1234567891Z",
        "bad",
        "🦀🦀🦀🦀🦀Z",
    ] {
        assert!(dates::instant(s).is_err());
    }
}
#[test]
fn local_resolution_exposes_both_folds_and_rejects_dst_gap() {
    for (local, tz) in [
        ("0001-01-01T00:00", "Asia/Tokyo"),
        ("9999-12-31T23:59", "America/New_York"),
    ] {
        assert!(
            dates::resolve(&dates::Resolve {
                local: local.into(),
                time_zone: tz.into()
            })
            .is_err()
        );
    }
    let resolve = |s: &str| {
        dates::resolve(&dates::Resolve {
            local: s.into(),
            time_zone: "America/New_York".into(),
        })
    };
    assert_eq!(
        resolve("2026-03-08T02:30").err(),
        Some("nonexistent_local_time")
    );
    let fold = resolve("2026-11-01T01:30").unwrap();
    assert_eq!(fold.len(), 2);
    assert_eq!(fold[0].instant, "2026-11-01T05:30:00.000000000Z");
    assert_eq!(fold[1].instant, "2026-11-01T06:30:00.000000000Z");
    assert!(fold[0].offset_time.ends_with("-04:00"));
    assert!(fold[1].offset_time.ends_with("-05:00"));
    assert_eq!(resolve("2026-03-08T03:30").unwrap().len(), 1);
    assert!(
        dates::resolve(&dates::Resolve {
            local: "2026-10-24T09:00".into(),
            time_zone: "Invalid/Zone".into()
        })
        .is_err()
    );
}
#[test]
fn query_midnights_follow_iana_dst_and_reject_ambiguous_or_skipped_boundaries() {
    let tz = dates::zone("America/New_York").unwrap();
    let a =
        dates::instant(&dates::midnight(dates::date("2026-03-08").unwrap(), tz).unwrap()).unwrap();
    let b =
        dates::instant(&dates::midnight(dates::date("2026-03-09").unwrap(), tz).unwrap()).unwrap();
    assert_eq!((b - a).num_hours(), 23);
    let tz = dates::zone("Pacific/Apia").unwrap();
    assert_eq!(
        dates::midnight(NaiveDate::from_ymd_opt(2011, 12, 30).unwrap(), tz).err(),
        Some("ambiguous_range_boundary")
    );
}
#[test]
fn event_snapshot_and_mutations_validate_full_types_and_preserve_text() {
    let mut data:EventData=serde_json::from_value(json!({"title":"  e\u{301} 🦀\n","description":null,"location":"","time":{"type":"timed","start_at":"2026-12-31T23:30:00+08:00","end_at":"2027-01-01T00:30:00+08:00","time_zone":"Asia/Hong_Kong"}})).unwrap();
    data.normalize().unwrap();
    assert!(data.valid());
    assert_eq!(data.title, "  e\u{301} 🦀\n");
    let create = Mutation {
        request_id: "first".into(),
        event_id: "id".into(),
        base_version: 0,
        operation: Operation::Create { data },
    };
    let old = create.apply(None).unwrap();
    let data:EventData=serde_json::from_value(json!({"title":"new","time":{"type":"all_day","start_date":"2024-02-29","end_date":"2024-03-02"}})).unwrap();
    let replace = Mutation {
        request_id: "next".into(),
        event_id: "id".into(),
        base_version: 1,
        operation: Operation::Replace { data },
    };
    let new = replace.apply(Some(&old)).unwrap();
    assert!(new.valid());
    assert_eq!(new.version, 2);
    let deletion = Mutation {
        request_id: "delete".into(),
        event_id: "id".into(),
        base_version: 2,
        operation: Operation::Delete {},
    };
    let gone = deletion.apply(Some(&new)).unwrap();
    assert!(gone.valid());
    assert!(gone.data.is_none());
    assert_eq!(create.apply(Some(&gone)).err(), Some("event_deleted"));
    for time in [
        json!({"type":"all_day","start_date":"2026-10-24","end_date":"2026-10-25","time_zone":"UTC"}),
        json!({"type":"timed","start_at":"2026-10-24T00:00:00Z","end_at":"2026-10-24T01:00:00Z","time_zone":"UTC","start_date":"2026-10-24"}),
    ] {
        assert!(serde_json::from_value::<EventData>(json!({"title":"valid","time":time})).is_err());
    }
}
