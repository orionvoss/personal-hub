use super::*;

impl Session {
    pub(super) async fn prepare_time(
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
                self.current(&target, "series", a).await?;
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
                self.current(&target, field, a).await?;
                path = format!(
                    "{target}/occurrences/{}/materialize",
                    a["date"].as_str().unwrap()
                );
                body = json!({"request_id":a["request_id"],"series_version":a["base_version"],"action":a["action"],"completed_at":a["completed_at"]});
            }
            "todo_series_end" => {
                self.current(&target, field, a).await?;
                path = format!("{target}/end");
                body["date"] = a["date"].clone();
            }
            "todo_skip" => {
                self.current(&target, field, a).await?;
                method = "PUT";
                path = format!("{target}/skip");
                body["skipped"] = a["skipped"].clone();
            }
            "event_delete" | "todo_delete" | "series_delete" | "project_delete"
            | "todo_series_delete" => {
                self.current(&target, field, a).await?;
                method = "DELETE";
                path = target;
            }
            _ => return Err(Fault::local("unknown_write_tool")),
        }

        Ok((method.into(), path, body))
    }
}
