use super::*;
use crate::mcp::baseline;

pub(in crate::mcp) fn valid_receipt(request: &crate::mcp::state::Frozen, data: &Value) -> bool {
    let tool = request.tool.as_str();
    if tool == "conflict_decide" {
        return data["saved"] == true
            && data["decision_id"] == request.arguments["request_id"]
            && data["conflict_id"] == request.arguments["id"];
    }
    if tool == "conflict_apply" {
        return data["decision_id"] == request.arguments["decision_id"]
            && data["conflict_id"] == request.arguments["id"]
            && data["result"].is_object();
    }
    if tool == "todo_series_materialize" {
        let todo = &data["todo"];
        let args = &request.arguments;
        let existing = data["existing"] == true;
        return baseline::valid("todo", todo)
            && todo["source"]["series_id"] == args["id"]
            && todo["source"]["nominal_date"] == args["date"]
            && if existing {
                args["action"] == "open" && data["sequence"].is_null()
            } else {
                todo["version"] == 1
                    && todo["deleted"] == false
                    && todo["completed"] == (args["action"] == "complete")
                    && todo["skipped"].as_bool().unwrap_or(false) == (args["action"] == "skip")
                    && todo["source"]["series_version"] == args["base_version"]
                    && data["sequence"].as_i64().is_some_and(|s| s > 0)
            };
    }
    let expected_version = request.arguments["base_version"]
        .as_i64()
        .and_then(|v| v.checked_add(1));
    if tool == "bill_confirm" {
        let Some(changes) = data["changes"].as_array() else {
            return false;
        };
        return changes.len() == 2
            && changes[0]["finance"]["kind"] == "transaction"
            && changes[1]["finance"]["kind"] == "bill_period"
            && changes[0]["sequence"]
                .as_i64()
                .zip(changes[1]["sequence"].as_i64())
                .is_some_and(|(a, b)| a > 0 && a.checked_add(1) == Some(b))
            && data["sequence"] == changes[1]["sequence"]
            && data["finance"] == changes[1]["finance"]
            && data["finance"]["id"] == request.arguments["id"]
            && data["finance"]["version"].as_i64() == expected_version
            && baseline::valid("finance", &changes[0]["finance"])
            && baseline::valid("finance", &changes[1]["finance"])
            && changes[1]["finance"]["data"]["handling"]["transaction_id"]
                == changes[0]["finance"]["id"]
            && data["reference_sequence"].is_i64();
    }
    if data["unchanged"] == true {
        return matches!(tool, "balance_adjust" | "bill_end")
            && data["finance"].is_null()
            && data["sequence"].is_null()
            && data["reference_sequence"].is_i64();
    }
    let field = if tool.starts_with("mail_") {
        "mail"
    } else if tool.starts_with("material_") {
        "material"
    } else if tool.starts_with("todo_series_") {
        "todo_series"
    } else if tool.starts_with("todo_") {
        "todo"
    } else if tool.starts_with("project_") {
        "project"
    } else if tool.starts_with("event_") {
        "event"
    } else if tool.starts_with("series_") {
        "series"
    } else {
        "finance"
    };
    baseline::valid(field, &data[field])
        && data[field]["id"] == request.arguments["id"]
        && data[field]["version"].as_i64() == expected_version
        && data["sequence"].as_i64().is_some_and(|v| v > 0)
        && (field != "material"
            || if tool == "material_delete" {
                data[field]["deleted"] == true
            } else {
                data[field]["deleted"] == false
                    && data[field]["data"] == request.arguments["data"]
                    && (tool != "material_create"
                        || data[field]["kind"] == request.arguments["kind"])
            })
}
