//! Finite task-to-HTTP mapping; no caller-supplied paths, URLs or methods.
use super::{client::Fault, schema};
use serde_json::Value;
type ReadRequest = (&'static str, String, Vec<(String, String)>, Option<String>);
pub(super) fn request(name: &str, a: &Value) -> Result<ReadRequest, Fault> {
    let id = a["id"].as_str().unwrap_or("");
    let mut query = Vec::new();
    let mut method = "GET";
    let mut body = None;
    let path = match name {
        "material_get" => format!("/materials/entries/{id}"),
        "mail_get" => format!("/mail/objects/{id}"),
        "mail_message_content" => format!("/mail/messages/{id}/content"),
        "vault_status" => "/vault/status".into(),
        "conflict_get" => format!("/sync/conflicts/{id}"),
        "event_get" => format!("/events/{id}"),
        "todo_get" => format!("/todos/{id}"),
        "todo_series_get" => format!("/todo-series/{id}"),
        "project_get" => format!("/projects/{id}"),
        "series_get" => format!("/event-series/{id}"),
        "series_exceptions" => format!("/event-series/{id}/exceptions"),
        "series_instance_get" => format!("/event-series/{id}/instances/{}", a["position"]),
        "finance_get" => format!("/finance/entries/{id}"),
        "bill_period_get" => format!(
            "/finance/bills/{id}/periods/{}",
            a["month"].as_str().unwrap()
        ),
        "resolve_time" => {
            method = "POST";
            body = Some(a.to_string());
            "/calendar/resolve-time".into()
        }
        _ => {
            query = schema::query(a);
            match name {
                "material_list" => "/materials/entries",
                "mail_accounts" => "/mail/accounts",
                "mail_folders" => "/mail/folders",
                "mail_messages" => "/mail/messages",
                "mail_drafts" => "/mail/drafts",
                "mail_operations" => "/mail/operations",
                "conflict_list" => "/sync/conflicts",
                "calendar_query" => "/events",
                "todo_list" => "/todos",
                "todo_series_list" => "/todo-series",
                "todo_series_occurrences" => "/todo-series/occurrences",
                "project_list" => "/projects",
                "series_list" => "/event-series",
                "finance_accounts" => "/finance/accounts",
                "transaction_query" => "/finance/transactions",
                "finance_month" => "/finance/month",
                "finance_categories" => "/finance/categories",
                "bill_list" => "/finance/bills",
                "bill_periods" => "/finance/bill-periods",
                _ => return Err(Fault::local("unknown_tool")),
            }
            .into()
        }
    };
    Ok((method, path, query, body))
}
