//! Read/compare/merge once, then freeze the formal HTTP request. Domain rules stay on HTTP.
use super::{client::Fault, schema, session::Session};
use serde_json::{Value, json};

pub(super) fn reread(tool: &str) -> &'static str {
    if matches!(tool, "conflict_decide" | "conflict_apply") {
        "conflict_get"
    } else if tool.starts_with("project_") {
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

mod conflicts;
mod finance;
mod mail;
mod material;
mod receipts;
mod time;
use conflicts::prepare_decision;
pub(super) use receipts::valid_receipt;

impl Session {
    pub(super) async fn current(
        &mut self,
        path: &str,
        field: &str,
        a: &Value,
    ) -> Result<Value, Fault> {
        let response = match self.http("GET", path, &[], None).await {
            Ok(v) => v,
            Err(f) if f.status == Some(404) => Value::Null,
            Err(f) => return Err(f),
        };
        let current = response[field].clone();
        if current["version"] != a["base_version"] {
            let id = a["id"].as_str().unwrap();
            let base = self
                .http(
                    "GET",
                    &format!("/sync/history/{field}/{id}"),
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
}

impl Session {
    pub(super) async fn prepare(
        &mut self,
        tool: &str,
        a: &Value,
    ) -> Result<(String, String, Value), Fault> {
        let id = a["id"].as_str().unwrap();
        if tool.starts_with("material_") {
            return material::prepare_material(tool, a);
        }
        if tool.starts_with("mail_") {
            return mail::prepare_mail(tool, a);
        }
        if tool == "conflict_apply" {
            return Ok((
                "POST".into(),
                format!("/sync/conflicts/{id}/apply"),
                json!({"decision_id":a["decision_id"]}),
            ));
        }
        if tool == "conflict_decide" {
            let path = format!("/sync/conflicts/{id}/decision");
            let review = self
                .http("GET", &format!("/sync/conflicts/{id}"), &[], None)
                .await?;
            return Ok((
                "POST".into(),
                path,
                prepare_decision(&review["conflict"], a)?,
            ));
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
}
