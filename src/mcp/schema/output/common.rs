//! Connection, baseline progress and explicit cross-domain conflict responses.
use super::time::time_snapshot;
use super::*;

pub(super) fn special(name: &str) -> Option<Value> {
    let seq = integer(0, i64::MAX);
    let boolean = json!({"type":"boolean"});
    let any_object = json!({"type":"object"});
    if name == "conflict_decide" {
        return Some(object(
            json!({"saved":{"const":true},"decision_id":id(),"conflict_id":id()}),
            &["saved", "decision_id", "conflict_id"],
        ));
    }
    if name == "conflict_apply" {
        return Some(object(
            json!({"decision_id":id(),"conflict_id":id(),"result":{"type":"object"}}),
            &["decision_id", "conflict_id", "result"],
        ));
    }
    if name == "conflict_list" {
        return Some(object(
            json!({"conflict_api_version":{"const":1},"next_after":nullable(id()),"has_more":boolean,"conflicts":array(object(json!({"id":id(),"entity_type":choices(&["record","todo","event","series","finance","project","todo_series","vault","mail","material"]),"entity_id":id(),"client_id":id(),"request_id":id(),"reason":string(),"resolved":boolean}),&["id","entity_type","entity_id","client_id","request_id","reason","resolved"]))}),
            &[
                "conflict_api_version",
                "next_after",
                "has_more",
                "conflicts",
            ],
        ));
    }
    if name == "conflict_get" {
        return Some(object(
            json!({"conflict_api_version":{"const":1},"conflict":object(json!({"id":id(),"client_id":id(),"entity_type":choices(&["record","todo","event","series","finance","project","todo_series","vault","mail","material"]),"entity_id":id(),"request_id":id(),"generation":string(),"base_version":seq,"base":nullable(any_object.clone()),"command":any_object,"local":any_object,"remote":nullable(any_object.clone()),"current":nullable(any_object.clone()),"occurrence_local":nullable(time_snapshot("todo")),"occurrence_remote":nullable(time_snapshot("todo")),"occurrence_current":nullable(time_snapshot("todo")),"reason":string(),"resolved":boolean,"base_available":boolean,"browser_required":boolean,"decisions":array(object(json!({"id":id(),"client_id":id(),"decision":any_object,"status":{"enum":[null,200,409]},"result":nullable(any_object)}),&["id","client_id","decision","status","result"]))}),&["id","client_id","entity_type","entity_id","request_id","generation","base_version","base","command","local","remote","current","reason","resolved","base_available","decisions"])}),
            &["conflict_api_version", "conflict"],
        ));
    }
    if matches!(name, "operation_status" | "retry_operation") {
        return Some(any_object);
    }
    None
}

pub(super) fn read(name: &str) -> Option<Value> {
    let seq = integer(0, i64::MAX);
    let boolean = json!({"type":"boolean"});
    Some(match name {
        "connection_status" => object(
            json!({"device":object(json!({"device_id":id(),"sync_generation":string(),"sync_protocol":{"const":crate::core::sync::PROTOCOL},"acknowledged_cursor":seq,"baseline_required":boolean}),&["device_id","sync_generation","sync_protocol","acknowledged_cursor","baseline_required"]),
            "pinned_generation":string(),"reference":reference(),"reference_sequence":seq,"allow_writes":boolean,"writes_ready":boolean,"baseline_complete":boolean,"cursor":seq,"snapshot_count":seq,"pending_request_id":nullable(id())}),
            &[
                "device",
                "pinned_generation",
                "reference",
                "reference_sequence",
                "allow_writes",
                "writes_ready",
                "baseline_complete",
                "cursor",
                "snapshot_count",
                "pending_request_id",
            ],
        ),
        "baseline_sync" => object(
            json!({"complete":boolean,"pages":seq,"applied":seq,"cursor":seq,"snapshot_count":seq,"links_complete":boolean,"next_tool":{"const":"baseline_sync"}}),
            &[
                "complete",
                "pages",
                "applied",
                "cursor",
                "snapshot_count",
                "links_complete",
            ],
        ),
        _ => return None,
    })
}
