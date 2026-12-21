//! Read/compare/merge once, then freeze the formal HTTP request. Domain rules stay on HTTP.
use super::{baseline, client::Fault, schema, session::Session, state::Frozen};
use serde_json::{Value, json};

pub(super) fn reread(tool: &str) -> &'static str {
    if tool.starts_with("project_") {
        "project_get"
    } else if tool.starts_with("mail_") {
        "mail_get"
    } else if tool.starts_with("material_") {
        "material_get"
    } else if tool.starts_with("todo_series_") {
        "todo_series_get"
    } else if tool.starts_with("todo_") {
        "todo_get"
    } else if tool.starts_with("event_") {
        "event_get"
    } else if tool.starts_with("series_") {
        "series_get"
    } else if matches!(tool, "bill_confirm" | "bill_skip") {
        "bill_period_get"
    } else {
        "finance_get"
    }
}

fn conflict(current: Value, tool: &str) -> Fault {
    Fault {
        code: "version_conflict".into(),
        status: Some(409),
        data: json!({"current":current,"reread_tool":reread(tool)}),
    }
}

pub(super) fn valid_receipt(request: &Frozen, data: &Value) -> bool {
    let tool = request.tool.as_str();
    if tool == "mail_sync" {
        let receipt = &data["sync"];
        return receipt["account_id"] == request.arguments["id"]
            && receipt["request_id"] == request.arguments["request_id"]
            && receipt["started_at"]
                .as_i64()
                .is_some_and(|timestamp| timestamp > 0);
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

fn prepare_mail(tool: &str, a: &Value) -> Result<(String, String, Value), Fault> {
    let id = a["id"].as_str().unwrap();
    let (path, body) = match tool {
        "mail_sync" => (
            format!("/mail/accounts/{id}/sync"),
            json!({"request_id":a["request_id"],"confirm":true}),
        ),
        "mail_organize" => (
            "/mail/commands".to_owned(),
            json!({"request_id":a["request_id"],"base_version":a["base_version"],"mail_object_id":a["id"],
                "operation":{"type":"annotate","local":a["local"]}}),
        ),
        _ => return Err(Fault::local("unknown_tool")),
    };
    Ok(("POST".into(), path, body))
}

fn prepare_material(tool: &str, a: &Value) -> Result<(String, String, Value), Fault> {
    let operation = match tool {
        "material_create" => json!({"type":"create","kind":a["kind"],"data":a["data"]}),
        "material_update" => json!({"type":"replace","data":a["data"]}),
        "material_delete" => json!({"type":"delete"}),
        _ => return Err(Fault::local("unknown_tool")),
    };
    Ok((
        "POST".into(),
        "/materials/commands".into(),
        json!({"request_id":a["request_id"],"material_id":a["id"],"base_version":a["base_version"],"operation":operation}),
    ))
}

impl Session {
    async fn current(&mut self, path: &str, field: &str, a: &Value) -> Result<Value, Fault> {
        let response = match self.http("GET", path, &[], None).await {
            Ok(v) => v,
            Err(f) if f.status == Some(404) => Value::Null,
            Err(f) => return Err(f),
        };
        let current = response[field].clone();
        if current["version"] != a["base_version"] {
            return Err(conflict(current, &format!("{field}_update")));
        }
        Ok(current)
    }

    pub(super) async fn prepare(
        &mut self,
        tool: &str,
        a: &Value,
    ) -> Result<(String, String, Value), Fault> {
        if tool.starts_with("material_") {
            return prepare_material(tool, a);
        }
        if tool.starts_with("mail_") {
            return prepare_mail(tool, a);
        }
        if tool.starts_with("event_")
            || tool.starts_with("todo_")
            || tool.starts_with("series_")
            || tool.starts_with("project_")
        {
            self.prepare_time(tool, a).await
        } else {
            self.prepare_finance(tool, a).await
        }
    }

    async fn prepare_time(
        &mut self,
        tool: &str,
        a: &Value,
    ) -> Result<(String, String, Value), Fault> {
        let id = a["id"].as_str().unwrap();
        let mut body = json!({"request_id":a["request_id"],"base_version":a["base_version"]});
        let mut method = "POST";
        let path;
        let (root, field) = if tool.starts_with("event_") {
            ("/events", "event")
        } else if tool.starts_with("project_") {
            ("/projects", "project")
        } else if tool.starts_with("todo_series_") {
            ("/todo-series", "todo_series")
        } else if tool.starts_with("todo_") {
            ("/todos", "todo")
        } else {
            ("/event-series", "series")
        };
        let target = format!("{root}/{id}");
        match tool {
            "event_create" | "todo_create" | "series_create" | "project_create"
            | "todo_series_create" => {
                path = root.to_owned();
                body["id"] = a["id"].clone();
                if tool == "todo_create" {
                    for (key, value) in a["data"].as_object().unwrap() {
                        body[key] = value.clone();
                    }
                } else {
                    body["data"] = a["data"].clone();
                    if tool == "series_create" {
                        body["rule"] = a["rule"].clone();
                    }
                }
            }
            "event_update" | "todo_update" | "series_update" | "project_update"
            | "todo_series_update" => {
                let current = self.current(&target, field, a).await?;
                method = "PUT";
                path = if tool == "todo_update" {
                    format!("{target}/scheduled-details")
                } else {
                    target
                };
                if tool == "todo_update" {
                    let mut details = schema::merge(&current, &a["patch"]);
                    // Explicit clears also clear the dependent part; never invent a completion instant.
                    if a["patch"]["completed"] == false && a["patch"].get("completed_at").is_none()
                    {
                        details["completed_at"] = Value::Null;
                    }
                    if a["patch"].get("plan").is_some_and(Value::is_null)
                        && a["patch"].get("extra_plans").is_none()
                    {
                        details["extra_plans"] = json!([]);
                    }
                    for key in [
                        "title",
                        "completed",
                        "completed_at",
                        "plan",
                        "deadline",
                        "relations",
                    ] {
                        body[key] = details[key].clone();
                    }
                    body["extra_plans"] = details
                        .get("extra_plans")
                        .cloned()
                        .unwrap_or_else(|| json!([]));
                } else if matches!(
                    tool,
                    "event_update" | "project_update" | "todo_series_update"
                ) {
                    body["data"] = schema::merge(&current["data"], &a["patch"]);
                } else {
                    body["data"] = if let Some(patch) = a["patch"].get("event") {
                        schema::merge(&current["data"]["event"], patch)
                    } else {
                        current["data"]["event"].clone()
                    };
                    body["rule"] = a["patch"]
                        .get("rule")
                        .unwrap_or(&current["data"]["rule"])
                        .clone();
                }
            }
            "series_instance_update" => {
                self.current(&target, "series", a).await?;
                path = format!("{target}/instances/{}", a["position"]);
                let projection = self.http("GET", &path, &[], None).await?;
                if projection["instance"]["version"] != a["base_version"] {
                    return Err(conflict(projection["instance"].clone(), tool));
                }
                method = "PUT";
                body["data"] = schema::merge(&projection["instance"]["data"], &a["patch"]);
            }
            "series_instance_cancel" | "series_instance_restore" => {
                path = format!(
                    "{target}/instances/{}{}",
                    a["position"],
                    if tool == "series_instance_restore" {
                        "/restore"
                    } else {
                        ""
                    }
                );
                method = if tool == "series_instance_restore" {
                    "POST"
                } else {
                    "DELETE"
                };
            }
            "todo_series_materialize" => {
                path = format!(
                    "{target}/occurrences/{}/materialize",
                    a["date"].as_str().unwrap()
                );
                body = json!({"request_id":a["request_id"],"series_version":a["base_version"],"action":a["action"],"completed_at":a["completed_at"]});
            }
            "todo_series_end" => {
                path = format!("{target}/end");
                body["date"] = a["date"].clone();
            }
            "todo_skip" => {
                method = "PUT";
                path = format!("{target}/skip");
                body["skipped"] = a["skipped"].clone();
            }
            "event_delete" | "todo_delete" | "series_delete" | "project_delete"
            | "todo_series_delete" => {
                method = "DELETE";
                path = target;
            }
            _ => return Err(Fault::local("unknown_write_tool")),
        }

        Ok((method.into(), path, body))
    }

    async fn prepare_finance(
        &mut self,
        tool: &str,
        a: &Value,
    ) -> Result<(String, String, Value), Fault> {
        let id = a["id"].as_str().unwrap();
        let mut body = json!({"request_id":a["request_id"],"base_version":a["base_version"]});
        let method = "POST";
        let path = "/finance/commands".into();
        body["id"] = a["id"].clone();
        let creating = a["base_version"] == 0;
        let current = if !creating {
            self.current(&format!("/finance/entries/{id}"), "finance", a)
                .await?
        } else {
            Value::Null
        };
        let expected = if tool.starts_with("account_") {
            "account"
        } else if tool.starts_with("budget_") {
            "budget"
        } else if tool.starts_with("bill_") {
            "bill_plan"
        } else {
            "transaction"
        };
        if !creating && current["kind"] != expected {
            return Err(Fault::local("wrong_entity_kind"));
        }
        let operation = match tool {
            "transaction_create" | "account_create" | "budget_create" | "budget_update" => {
                let mut data = a["data"].clone();
                data["type"] = json!(expected);
                json!({"type":"put","data":data})
            }
            "transaction_update" | "account_update" => {
                if tool == "transaction_update" && current["data"]["kind"] == "adjustment" {
                    return Err(Fault::local("adjustment_requires_balance_adjust"));
                }
                let data = schema::merge(&current["data"], &a["patch"]);
                json!({"type":"put","data":data})
            }
            "transaction_delete" | "account_delete" | "budget_delete" | "bill_delete" => {
                json!({"type":"delete"})
            }
            "bill_create" => {
                json!({"type":"create_bill","start_month":a["start_month"],"terms":a["terms"],"end_date":a["end_date"]})
            }
            "bill_update" => {
                json!({"type":"edit_bill","terms":a["terms"],"end_date":a["end_date"]})
            }
            "bill_end" => json!({"type":"end_bill"}),
            "balance_adjust" => {
                if !creating && current["data"]["kind"] != "adjustment" {
                    return Err(Fault::local(
                        "ordinary_transaction_requires_transaction_update",
                    ));
                }
                let mut operation = schema::object_map(a);
                for key in ["request_id", "id", "base_version", "confirm"] {
                    operation.remove(key);
                }
                operation.insert("type".into(), json!("adjust"));
                Value::Object(operation)
            }
            "bill_confirm" | "bill_skip" => {
                let plan = a["plan_id"].as_str().unwrap();
                let month = a["month"].as_str().unwrap();
                let period = self
                    .http(
                        "GET",
                        &format!("/finance/bills/{plan}/periods/{month}"),
                        &[],
                        None,
                    )
                    .await?;
                if period["period"]["id"] != a["id"]
                    || period["period"]["plan_version"] != a["plan_version"]
                    || period["period"]["version"] != a["base_version"]
                {
                    return Err(conflict(period, tool));
                }
                let mut operation = json!({"type":if tool=="bill_confirm" {"confirm_bill"}else{"skip_bill"},"plan_id":a["plan_id"],"plan_version":a["plan_version"],"month":a["month"]});
                if tool == "bill_confirm" {
                    operation["account_version"] = a["account_version"].clone();
                    operation["transaction"] = a["transaction"].clone();
                }
                operation
            }
            _ => return Err(Fault::local("unknown_write_tool")),
        };
        body["operation"] = operation;

        Ok((method.into(), path, body))
    }
}
