use super::*;

pub(super) fn todo_operation(todo: &Value, kind: &str) -> Value {
    let recurring = kind == "set_scheduled_details" && !todo["source"].is_null();
    let mut operation = json!({"type":if recurring {"set_recurring_details"} else {kind},"title":todo["title"],"completed":todo["completed"],
        "completed_at":todo["completed_at"],"deadline":todo["deadline"],"plan":todo["plan"],
        "extra_plans":todo.get("extra_plans").cloned().unwrap_or_else(||json!([])),"relations":todo["relations"]});
    if recurring {
        operation["skipped"] = json!(todo["skipped"].as_bool().unwrap_or(false));
    }
    operation
}

// Prepare an owner-selected whole candidate. Arbitrary field combinations remain
// on the existing domain tools, and the server rechecks the saved viewing version.
pub(super) fn prepare_decision(candidate: &Value, args: &Value) -> Result<Value, Fault> {
    if candidate["entity_type"] == "vault" || candidate["browser_required"] == true {
        return Err(Fault::local("vault_browser_required"));
    }
    let current = &candidate["current"];
    if current["version"].as_i64().unwrap_or(0) != args["expected_version"].as_i64().unwrap() {
        return Err(conflict(current.clone(), "conflict_decide"));
    }
    let action = match args["choice"].as_str().unwrap() {
        "keep_remote" => "keep_remote",
        "use_local" => "submit",
        "recreate_local" => "recreate",
        _ => return Err(Fault::local("invalid_arguments")),
    };
    let mut decision = json!({
        "decision_id":args["request_id"], "expected_version":args["expected_version"],
        "action":action, "confirm":true
    });
    if action == "keep_remote" {
        return Ok(decision);
    }
    let kind = candidate["entity_type"]
        .as_str()
        .ok_or_else(|| Fault::local("invalid_conflict_response"))?;
    let local = &candidate["local"];
    let explicit = !local["candidate_kind"].is_null();
    let mut command = candidate["command"].clone();
    command["request_id"] = args["request_id"].clone();
    if action == "recreate" {
        if current["deleted"] != true {
            return Err(Fault::local("recreate_requires_tombstone"));
        }
        if local["deleted"] == true
            || explicit
            || (kind == "todo" && !local["source"].is_null())
            || (kind == "todo_series" && !local["data"]["ended_on"].is_null())
            || (kind == "series"
                && local["data"]["exceptions"]
                    .as_array()
                    .is_some_and(|a| !a.is_empty()))
            || (kind == "finance" && local["kind"] == "account")
        {
            return Err(Fault::local("candidate_requires_explicit_new_record"));
        }
        let field = match kind {
            "record" => "record_id",
            "todo" => "todo_id",
            "event" => "event_id",
            "series" => "series_id",
            "todo_series" => "todo_series_id",
            "project" => "project_id",
            "material" => "material_id",
            "finance" => "id",
            "mail" if local["kind"] == "draft" => "mail_object_id",
            _ => return Err(Fault::local("invalid_conflict_response")),
        };
        command[field] = args["new_id"].clone();
        command["base_version"] = json!(0);
        match kind {
            "material" => {
                command["operation"] =
                    json!({"type":"create","kind":local["kind"],"data":local["data"]});
            }
            "mail" => command["operation"]["type"] = json!("create_draft"),
            "event" | "series" | "project" | "todo_series" => {
                command["operation"]["type"] = json!("create")
            }
            "todo" => {
                command["operation"] = todo_operation(local, "create_scheduled");
            }
            _ => {}
        }
    } else {
        if current["deleted"] == true {
            return Err(Fault::local("deleted_entity_requires_new_id"));
        }
        command["base_version"] = args["expected_version"].clone();
        if kind == "material" && local["deleted"] != true {
            command["operation"] = json!({"type":"replace","data":local["data"]});
        }
        if kind == "mail" && command["operation"]["type"] == "create_draft" {
            command["operation"]["type"] = json!("replace_draft");
        }
        if local["deleted"] != true && !explicit {
            if kind == "todo" && command["operation"]["type"] != "set_skipped" {
                command["operation"] = todo_operation(local, "set_scheduled_details");
            } else if matches!(kind, "event" | "series" | "project" | "todo_series")
                && command["operation"]["type"] == "create"
            {
                command["operation"]["type"] = json!("replace");
            }
        }
    }
    decision["command"] = command;
    Ok(decision)
}
