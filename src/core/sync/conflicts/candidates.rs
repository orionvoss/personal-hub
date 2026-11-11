use super::*;

pub(super) fn entity_id<'a>(kind: &str, r: &'a Value) -> Option<&'a str> {
    r[match kind {
        "record" => "record_id",
        "todo" => "todo_id",
        "event" => "event_id",
        "series" => "series_id",
        "todo_series" => "todo_series_id",
        "project" => "project_id",
        "vault" => "vault_object_id",
        "mail" => "mail_object_id",
        "material" => "material_id",
        _ => "id",
    }]
    .as_str()
}
pub(super) fn canonical_command(kind: &str, command: Value) -> Result<String, ApiError> {
    match kind {
        "record" => serde_json::to_string(
            &serde_json::from_value::<super::super::model::Push>(command)
                .map_err(|_| ApiError::bad_request("invalid_decision_command"))?,
        )
        .map_err(|_| ApiError::internal()),
        "todo" => crate::modules::time::todos::sync_canonical(command),
        "event" => crate::modules::time::events::sync_canonical(command),
        "series" => crate::modules::time::recurrence::sync_canonical(command),
        "todo_series" => crate::modules::time::todo_series::sync_canonical(command),
        "finance" => crate::modules::finance::sync_canonical(command),
        "vault" => crate::modules::vault::sync_canonical(command),
        "mail" => crate::modules::mail::sync_canonical(command),
        "material" => crate::modules::material::sync_canonical(command),
        "project" => crate::modules::time::projects::sync_canonical(command),
        _ => Err(ApiError::bad_request("invalid_entity_type")),
    }
}
pub(super) fn local_candidate(kind: &str, base: &Value, r: &Value) -> Value {
    let mut local = base.clone();
    if local.is_null() {
        local = json!({"id":entity_id(kind,r),"version":r["base_version"],"deleted":false});
    }
    let op = &r["operation"];
    if kind == "material" {
        if op["type"] == "create" {
            local["kind"] = op["kind"].clone();
        }
        local["data"] = op.get("data").cloned().unwrap_or(Value::Null);
        local["deleted"] = json!(op["type"] == "delete");
        return local;
    }
    if kind == "mail" {
        match op["type"].as_str().unwrap_or("") {
            "create_draft" | "replace_draft" => {
                local["kind"] = json!("draft");
                local["data"] = op["data"].clone();
            }
            "delete_draft" => {
                local["deleted"] = json!(true);
                local["data"] = Value::Null;
            }
            "annotate" => local["data"]["local"] = op["local"].clone(),
            "update_account" => {
                local["data"]["label"] = op["label"].clone();
                local["data"]["enabled"] = op["enabled"].clone();
            }
            _ => return json!({"candidate_kind":"explicit_command","base":base,"operation":op}),
        }
        return local;
    }
    if kind == "vault" {
        local["kind"] = json!(if entity_id(kind, r) == Some("vault-header") {
            "header"
        } else {
            "item"
        });
        local["data"] = op.get("data").cloned().unwrap_or(Value::Null);
        local["deleted"] = json!(op["type"] == "delete");
        return local;
    }
    match op["type"].as_str().unwrap_or("") {
        "put" if kind == "record" => local["content"] = op["content"].clone(),
        "put" | "replace" if matches!(kind, "event" | "finance") => {
            local["data"] = op["data"].clone()
        }
        "create" if kind == "event" => local["data"] = op["data"].clone(),
        "create" | "replace" if matches!(kind, "project" | "todo_series") => {
            local["data"] = op["data"].clone()
        }
        "end" if kind == "todo_series" => local["data"]["ended_on"] = op["date"].clone(),
        "create" | "replace" if kind == "series" => {
            if local["data"].is_null() {
                local["data"] = json!({"exceptions":[]});
            }
            local["data"]["event"] = op["event"].clone();
            local["data"]["rule"] = op["rule"].clone();
        }
        "delete" => {
            local["deleted"] = json!(true);
            if kind == "record" {
                local["content"] = Value::Null;
            } else if kind == "todo" {
                local["title"] = Value::Null;
                local["completed"] = Value::Null;
                local.as_object_mut().unwrap().remove("deadline");
                local.as_object_mut().unwrap().remove("plan");
                local.as_object_mut().unwrap().remove("relations");
                local.as_object_mut().unwrap().remove("extra_plans");
                local.as_object_mut().unwrap().remove("completed_at");
                local.as_object_mut().unwrap().remove("skipped");
            } else {
                local["data"] = Value::Null;
            }
        }
        _ if kind == "todo" => {
            for name in [
                "title",
                "completed",
                "deadline",
                "plan",
                "relations",
                "extra_plans",
                "completed_at",
                "skipped",
            ] {
                if let Some(value) = op.get(name) {
                    if (value.is_null()
                        && matches!(name, "deadline" | "plan" | "relations" | "completed_at"))
                        || (name == "extra_plans" && value.as_array().is_some_and(Vec::is_empty))
                        || (name == "skipped" && value.as_bool() == Some(false))
                    {
                        local.as_object_mut().unwrap().remove(name);
                    } else {
                        local[name] = value.clone();
                    }
                }
            }
            if local.get("completed").is_none() {
                local["completed"] = json!(false);
            }
            if local["completed"] == false {
                local.as_object_mut().unwrap().remove("completed_at");
            }
            if op.get("plan").is_some_and(Value::is_null) {
                local.as_object_mut().unwrap().remove("extra_plans");
            }
        }
        _ => return json!({"candidate_kind":"explicit_command","base":base,"operation":op}),
    }
    local
}
