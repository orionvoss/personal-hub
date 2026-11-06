//! Read/compare/merge once, then freeze the formal HTTP request. Domain rules stay on HTTP.
use super::{client::Fault, schema, session::Session};
use serde_json::{Value, json};

pub(super) fn reread(tool: &str) -> &'static str {
    if tool.starts_with("todo_") {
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
impl Session {
    async fn current(
        &mut self,
        path: &str,
        field: &str,
        a: &Value,
        _tool: &str,
    ) -> Result<Value, Fault> {
        let response = match self.http("GET", path, &[], None).await {
            Ok(v) => v,
            Err(f) if f.status == Some(404) => Value::Null,
            Err(f) => return Err(f),
        };
        let current = response[field].clone();
        if current["version"] != a["base_version"] {
            let kind = match field {
                "todo" => "todo",
                "event" => "event",
                "series" => "series",
                _ => "finance",
            };
            let id = a["id"].as_str().unwrap();
            let base = self
                .http(
                    "GET",
                    &format!("/sync/history/{kind}/{id}"),
                    &[("version".into(), a["base_version"].to_string())],
                    None,
                )
                .await?;
            if base["snapshot"]["version"] != a["base_version"] {
                return Err(Fault::local("common_base_unavailable"));
            }
            // Build the original old-version request from its verified base.
            // The formal domain rejects it and durably records all candidates.
            return Ok(base["snapshot"].clone());
        }
        Ok(current)
    }
    pub(super) async fn prepare(
        &mut self,
        tool: &str,
        a: &Value,
    ) -> Result<(String, String, Value), Fault> {
        let id = a["id"].as_str().unwrap();
        if tool == "conflict_apply" {
            return Ok((
                "POST".into(),
                format!("/sync/conflicts/{id}/apply"),
                json!({"decision_id":a["decision_id"]}),
            ));
        }
        if tool == "conflict_decide" {
            let review = self
                .http("GET", &format!("/sync/conflicts/{id}"), &[], None)
                .await?;
            let c = &review["conflict"];
            if c["current"]["version"].as_i64().unwrap_or(0)
                != a["expected_version"].as_i64().unwrap()
            {
                return Err(conflict(c["current"].clone(), tool));
            }
            let action = match a["choice"].as_str().unwrap() {
                "keep_remote" => "keep_remote",
                "use_local" => "submit",
                _ => "recreate",
            };
            let mut body = json!({"decision_id":a["request_id"],"expected_version":a["expected_version"],"action":action,"confirm":true});
            if action != "keep_remote" {
                let mut command = c["command"].clone();
                let kind = c["entity_type"]
                    .as_str()
                    .ok_or_else(|| Fault::local("invalid_conflict_response"))?;
                let local = &c["local"];
                if action == "submit"
                    && local["deleted"] != true
                    && local["candidate_kind"].is_null()
                {
                    if kind == "todo" {
                        command["operation"] = json!({"type":"set_planned_details","title":local["title"],"completed":local["completed"],"deadline":local["deadline"],"plan":local["plan"]});
                    } else if matches!(kind, "event" | "series")
                        && command["operation"]["type"] == "create"
                    {
                        command["operation"]["type"] = json!("replace");
                    }
                }
                command["request_id"] = a["request_id"].clone();
                command["base_version"] = if action == "recreate" {
                    json!(0)
                } else {
                    a["expected_version"].clone()
                };
                if action == "recreate" {
                    if local["deleted"] == true
                        || !local["candidate_kind"].is_null()
                        || (kind == "todo" && local["completed"] == true)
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
                        "finance" => "id",
                        _ => return Err(Fault::local("invalid_conflict_response")),
                    };
                    command[field] = a["new_id"].clone();
                    if matches!(kind, "event" | "series") {
                        command["operation"]["type"] = json!("create");
                    }
                    if kind == "todo" {
                        let local = &c["local"];
                        command["operation"] = if !local["plan"].is_null() {
                            json!({"type":"create_with_plan","title":local["title"],"deadline":local["deadline"],"plan":local["plan"]})
                        } else if !local["deadline"].is_null() {
                            json!({"type":"create_with_deadline","title":local["title"],"deadline":local["deadline"]})
                        } else {
                            json!({"type":"create","title":local["title"]})
                        };
                    }
                }
                body["command"] = command;
            }
            return Ok((
                "POST".into(),
                format!("/sync/conflicts/{id}/decision"),
                body,
            ));
        }
        let mut body = json!({"request_id":a["request_id"],"base_version":a["base_version"]});
        let mut method = "POST";
        let path;
        if tool.starts_with("event_") || tool.starts_with("todo_") || tool.starts_with("series_") {
            let (root, field) = if tool.starts_with("event_") {
                ("/events", "event")
            } else if tool.starts_with("todo_") {
                ("/todos", "todo")
            } else {
                ("/event-series", "series")
            };
            let target = format!("{root}/{id}");
            match tool {
                "event_create" | "todo_create" | "series_create" => {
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
                "event_update" | "todo_update" | "series_update" => {
                    let current = self.current(&target, field, a, tool).await?;
                    method = "PUT";
                    path = if tool == "todo_update" {
                        format!("{target}/details")
                    } else {
                        target
                    };
                    if tool == "todo_update" {
                        let details = schema::merge(&current, &a["patch"]);
                        for key in ["title", "completed", "plan", "deadline"] {
                            body[key] = details[key].clone();
                        }
                    } else if tool == "event_update" {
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
                    self.current(&target, "series", a, tool).await?;
                    path = format!("{target}/instances/{}", a["position"]);
                    let projection = self.http("GET", &path, &[], None).await?;
                    if projection["instance"]["version"] != a["base_version"] {
                        return Err(conflict(projection["instance"].clone(), tool));
                    }
                    method = "PUT";
                    body["data"] = schema::merge(&projection["instance"]["data"], &a["patch"]);
                }
                "series_instance_cancel" | "series_instance_restore" => {
                    self.current(&target, "series", a, tool).await?;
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
                "event_delete" | "todo_delete" | "series_delete" => {
                    self.current(&target, field, a, tool).await?;
                    method = "DELETE";
                    path = target;
                }
                _ => return Err(Fault::local("unknown_write_tool")),
            }
        } else {
            path = "/finance/commands".into();
            body["id"] = a["id"].clone();
            let creating = a["base_version"] == 0;
            let current = if !creating {
                self.current(&format!("/finance/entries/{id}"), "finance", a, tool)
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
        }
        Ok((method.into(), path, body))
    }
}

pub(super) fn valid_receipt(request: &super::state::Frozen, data: &Value) -> bool {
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
                .is_some_and(|(a, b)| a > 0 && b == a + 1)
            && data["sequence"] == changes[1]["sequence"]
            && data["finance"] == changes[1]["finance"]
            && data["finance"]["id"] == request.arguments["id"]
            && data["finance"]["version"].as_i64() == expected_version
            && super::baseline::valid("finance", &changes[0]["finance"])
            && super::baseline::valid("finance", &changes[1]["finance"])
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
    let field = if tool.starts_with("todo_") {
        "todo"
    } else if tool.starts_with("event_") {
        "event"
    } else if tool.starts_with("series_") {
        "series"
    } else {
        "finance"
    };
    super::baseline::valid(field, &data[field])
        && data[field]["id"] == request.arguments["id"]
        && data[field]["version"].as_i64() == expected_version
        && data["sequence"].as_i64().is_some_and(|v| v > 0)
}
