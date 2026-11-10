//! Apply full snapshots before confirming each page; links are checked at the end.
use super::{client::Fault, session::Session};
use crate::{
    core::identity::valid_id,
    modules::{
        finance::Snapshot,
        time::{events::Event, recurrence::Series, todos::Todo},
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

// This is a private checkpoint, never a network vault Snapshot. The adapter only
// needs versions and header references; ciphertext belongs in the vault client.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct VaultMetadata {
    metadata_format: u8,
    id: String,
    kind: crate::modules::vault::Kind,
    version: i64,
    deleted: bool,
    vault_id: Option<String>,
    key_id: Option<String>,
}

pub(super) fn compact_vault(snapshot: &Value) -> Option<Value> {
    use crate::modules::vault::{Data, Snapshot};
    let snapshot: Snapshot = serde_json::from_value(snapshot.clone()).ok()?;
    if !snapshot.valid() {
        return None;
    }
    let (vault_id, key_id) = match snapshot.data {
        Some(Data::Header(data)) => (Some(data.vault_id), Some(data.key_id)),
        Some(Data::Item(data)) => (Some(data.vault_id), Some(data.key_id)),
        None => (None, None),
    };
    serde_json::to_value(VaultMetadata {
        metadata_format: 1,
        id: snapshot.id,
        kind: snapshot.kind,
        version: snapshot.version,
        deleted: snapshot.deleted,
        vault_id,
        key_id,
    })
    .ok()
}

pub(super) fn valid_cached(kind: &str, snapshot: &Value) -> bool {
    use crate::modules::vault::{HEADER_ID, Kind};
    if kind != "vault" {
        return valid(kind, snapshot);
    }
    // Require the two nullable identities to be present too; do not accept a
    // truncated or mixed wire/cache representation as a checkpoint.
    if !snapshot.as_object().is_some_and(|fields| fields.len() == 7) {
        return false;
    }
    let Ok(metadata) = serde_json::from_value::<VaultMetadata>(snapshot.clone()) else {
        return false;
    };
    let identity = metadata.vault_id.as_deref().is_some_and(valid_id)
        && metadata.key_id.as_deref().is_some_and(valid_id);
    metadata.metadata_format == 1
        && valid_id(&metadata.id)
        && metadata.version > 0
        && match metadata.kind {
            Kind::Header => metadata.id == HEADER_ID && !metadata.deleted && identity,
            Kind::Item => {
                metadata.id != HEADER_ID
                    && if metadata.deleted {
                        metadata.vault_id.is_none() && metadata.key_id.is_none()
                    } else {
                        identity
                    }
            }
        }
}

pub(super) fn valid(kind: &str, snapshot: &Value) -> bool {
    if !snapshot["id"].as_str().is_some_and(valid_id)
        || !snapshot["version"].as_i64().is_some_and(|v| v > 0)
        || !snapshot["deleted"].is_boolean()
    {
        return false;
    }
    match kind {
        "record" => {
            snapshot.as_object().is_some_and(|m| m.len() == 4)
                && if snapshot["deleted"] == true {
                    snapshot["content"].is_null()
                } else {
                    snapshot["content"].is_string()
                }
        }
        "todo" => serde_json::from_value::<Todo>(snapshot.clone()).is_ok_and(|todo| {
            if !todo.valid_recurrence() {
                return false;
            }
            if todo.deleted {
                todo.title.is_none()
                    && todo.completed.is_none()
                    && todo.deadline.is_none()
                    && todo.plan.is_none()
                    && todo.relations.is_none()
                    && todo.extra_plans.is_empty()
                    && todo.completed_at.is_none()
            } else {
                todo.title
                    .as_ref()
                    .is_some_and(|title| crate::modules::time::text::valid_title(title))
                    && todo.completed.is_some()
                    && todo.deadline.as_ref().is_none_or(|d| d.valid())
                    && todo.plan.as_ref().is_none_or(|p| p.valid())
                    && todo.relations.as_ref().is_none_or(|r| r.valid())
                    && todo.valid_execution()
            }
        }),
        "project" => {
            serde_json::from_value::<crate::modules::time::projects::Project>(snapshot.clone())
                .is_ok_and(|p| p.valid())
        }
        "todo_series" => serde_json::from_value::<crate::modules::time::todo_series::TodoSeries>(
            snapshot.clone(),
        )
        .is_ok_and(|s| s.valid()),
        "event" => {
            serde_json::from_value::<Event>(snapshot.clone()).is_ok_and(|event| event.valid())
        }
        "series" => {
            serde_json::from_value::<Series>(snapshot.clone()).is_ok_and(|series| series.valid())
        }
        "material" => {
            serde_json::from_value::<crate::modules::material::Snapshot>(snapshot.clone())
                .is_ok_and(|s| s.valid())
        }
        "mail" => serde_json::from_value::<crate::modules::mail::Snapshot>(snapshot.clone())
            .is_ok_and(|s| s.valid()),
        "vault" => serde_json::from_value::<crate::modules::vault::Snapshot>(snapshot.clone())
            .is_ok_and(|s| s.valid()),
        "finance" => {
            serde_json::from_value::<Snapshot>(snapshot.clone()).is_ok_and(|s| s.valid_public())
                && matches!(
                    snapshot["kind"].as_str(),
                    Some("account" | "transaction" | "budget" | "bill_plan" | "bill_period")
                )
                && (snapshot["deleted"] == true) == snapshot["data"].is_null()
                && (snapshot["deleted"] == true || snapshot["data"]["type"] == snapshot["kind"])
        }
        _ => false,
    }
}

impl Session {
    pub(super) async fn sync_baseline(&mut self, arguments: &Value) -> Result<Value, Fault> {
        let pages = arguments["max_pages"].as_u64().unwrap_or(100);
        let size = arguments["page_size"].as_u64().unwrap_or(100);
        self.journal.state.baseline_complete = false;
        self.save()?;
        let mut applied = 0;
        for page_index in 0..pages {
            let before = self.journal.state.cursor;
            let page = self
                .http(
                    "GET",
                    "/sync/changes",
                    &[
                        ("after".into(), before.to_string()),
                        ("limit".into(), size.to_string()),
                    ],
                    None,
                )
                .await?;
            let changes = page["changes"]
                .as_array()
                .ok_or_else(|| Fault::local("invalid_baseline"))?;
            let mut state = self.journal.state.clone();
            for change in changes {
                let sequence = change["sequence"]
                    .as_i64()
                    .ok_or_else(|| Fault::local("invalid_baseline"))?;
                let kind = change["entity_type"]
                    .as_str()
                    .ok_or_else(|| Fault::local("invalid_baseline"))?;
                let snapshot = &change[kind];
                if Some(sequence) != state.cursor.checked_add(1) || !valid(kind, snapshot) {
                    return Err(Fault::local("invalid_baseline"));
                }
                let key = format!("{kind}:{}", snapshot["id"].as_str().unwrap());
                let expected = state
                    .snapshots
                    .get(&key)
                    .and_then(|v| v["version"].as_i64())
                    .unwrap_or(0)
                    .checked_add(1);
                if snapshot["version"].as_i64() != expected {
                    return Err(Fault::local("invalid_baseline_version"));
                }
                let checkpoint = if kind == "vault" {
                    compact_vault(snapshot).ok_or_else(|| Fault::local("invalid_baseline"))?
                } else {
                    snapshot.clone()
                };
                state.snapshots.insert(key, checkpoint);
                state.cursor = sequence;
                applied += 1;
            }
            if page["next_cursor"] != state.cursor
                || !page["has_more"].is_boolean()
                || !page["high_watermark"]
                    .as_i64()
                    .is_some_and(|n| n >= state.cursor)
                || (page["has_more"] == true && changes.is_empty())
                || (page["has_more"] == false && page["high_watermark"] != state.cursor)
            {
                return Err(Fault::local("invalid_baseline"));
            }
            // A crash after persist and before ack is recovered by acking this exact
            // applied cursor on the next live connection; never jump to high_watermark.
            self.journal.state = state;
            self.save()?;
            let ack = self
                .http(
                    "POST",
                    "/sync/ack",
                    &[],
                    Some(&json!({"cursor":self.journal.state.cursor}).to_string()),
                )
                .await?;
            if ack["acknowledged_cursor"] != self.journal.state.cursor {
                return Err(Fault::local("invalid_baseline_ack"));
            }
            if page["has_more"] == false {
                self.check_links()?;
                let me = self.connect().await?;
                if me["baseline_required"] != false {
                    return Err(Fault::local("baseline_required"));
                }
                self.journal.state.baseline_complete = true;
                self.save()?;
                return Ok(
                    json!({"complete":true,"pages":page_index+1,"applied":applied,"cursor":self.journal.state.cursor,
                    "snapshot_count":self.journal.state.snapshots.len(),"links_complete":true}),
                );
            }
        }
        Ok(
            json!({"complete":false,"pages":pages,"applied":applied,"cursor":self.journal.state.cursor,
            "snapshot_count":self.journal.state.snapshots.len(),"links_complete":false,"next_tool":"baseline_sync"}),
        )
    }

    fn check_links(&self) -> Result<(), Fault> {
        let header = self.journal.state.snapshots.get("vault:vault-header");
        for (key, snapshot) in &self.journal.state.snapshots {
            if key.starts_with("vault:")
                && snapshot["kind"] == "item"
                && header.is_none_or(|h| {
                    h["kind"] != "header"
                        || h["deleted"] != false
                        || (snapshot["deleted"] == false
                            && (snapshot["vault_id"] != h["vault_id"]
                                || snapshot["key_id"] != h["key_id"]))
                })
            {
                return Err(Fault::local("incomplete_baseline_links"));
            }
        }
        for (key, snapshot) in &self.journal.state.snapshots {
            if !key.starts_with("mail:")
                || snapshot["deleted"] == true
                || snapshot["kind"] == "account"
            {
                continue;
            }
            let data = &snapshot["data"];
            let account_id = data["account_id"]
                .as_str()
                .ok_or_else(|| Fault::local("invalid_baseline_links"))?;
            if self
                .journal
                .state
                .snapshots
                .get(&format!("mail:{account_id}"))
                .is_none_or(|s| s["kind"] != "account" || s["deleted"] != false)
            {
                return Err(Fault::local("incomplete_baseline_links"));
            }
        }
        let mut graph = crate::modules::time::relations::Graph::default();
        let mut projects = Vec::new();
        let mut todos = Vec::new();
        let mut todo_series = Vec::new();
        for (key, snapshot) in &self.journal.state.snapshots {
            if key.starts_with("project:") {
                let p: crate::modules::time::projects::Project =
                    serde_json::from_value(snapshot.clone())
                        .map_err(|_| Fault::local("invalid_baseline_links"))?;
                graph.put_project(&p);
                if !p.deleted {
                    projects.push(p);
                }
            } else if key.starts_with("todo:") {
                let t: Todo = serde_json::from_value(snapshot.clone())
                    .map_err(|_| Fault::local("invalid_baseline_links"))?;
                graph.put_todo(&t);
                if let Some(source) = &t.source
                    && self
                        .journal
                        .state
                        .snapshots
                        .get(&format!("todo_series:{}", source.series_id))
                        .is_none_or(|s| {
                            s["version"]
                                .as_i64()
                                .is_none_or(|v| v < source.series_version)
                        })
                {
                    return Err(Fault::local("incomplete_baseline_links"));
                }
                if !t.deleted {
                    todos.push(t);
                }
            } else if key.starts_with("todo_series:") {
                let series: crate::modules::time::todo_series::TodoSeries =
                    serde_json::from_value(snapshot.clone())
                        .map_err(|_| Fault::local("invalid_baseline_links"))?;
                graph.put_todo_series(&series);
                if !series.deleted {
                    todo_series.push(series);
                }
            }
        }
        for p in &projects {
            graph
                .check_project(p)
                .map_err(|_| Fault::local("invalid_baseline_links"))?;
        }
        for t in &todos {
            graph
                .check_todo(t)
                .map_err(|_| Fault::local("invalid_baseline_links"))?;
        }
        for series in &todo_series {
            graph
                .check_todo_series(series)
                .map_err(|_| Fault::local("invalid_baseline_links"))?;
        }

        for snapshot in self.journal.state.snapshots.values() {
            if snapshot["kind"] != "bill_period" || snapshot["deleted"] == true {
                continue;
            }
            let data = &snapshot["data"];
            let plan = data["plan_id"]
                .as_str()
                .ok_or_else(|| Fault::local("invalid_baseline_links"))?;
            if self
                .journal
                .state
                .snapshots
                .get(&format!("finance:{plan}"))
                .is_none_or(|s| s["kind"] != "bill_plan")
            {
                return Err(Fault::local("incomplete_baseline_links"));
            }
            if data["handling"]["status"] == "confirmed" {
                let id = data["handling"]["transaction_id"]
                    .as_str()
                    .ok_or_else(|| Fault::local("invalid_baseline_links"))?;
                if self
                    .journal
                    .state
                    .snapshots
                    .get(&format!("finance:{id}"))
                    .is_none_or(|s| s["kind"] != "transaction")
                {
                    return Err(Fault::local("incomplete_baseline_links"));
                }
            }
        }
        Ok(())
    }
}
