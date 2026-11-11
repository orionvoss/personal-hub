//! Exact historical request and snapshot serialization contracts.
use super::*;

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
