use super::model::*;
use serde_json::json;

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
