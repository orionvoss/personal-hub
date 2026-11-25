//! Full-stream application, private snapshot validation, and final link checks.
use super::{client::Fault, session::Session, state::State};
use crate::{
    core::identity::valid_id,
    modules::{
        finance::Snapshot,
        time::{events::Event, recurrence::Series, todos::Todo},
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

// Validate network snapshots and the compact private vault checkpoint.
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

pub(in crate::mcp) fn compact_vault(snapshot: &Value) -> Option<Value> {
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

pub(in crate::mcp) fn valid_cached(kind: &str, snapshot: &Value) -> bool {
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

pub(in crate::mcp) fn valid(kind: &str, snapshot: &Value) -> bool {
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
                    .is_some_and(|title| crate::modules::time::valid_title(title))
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

// Validate a page against a small overlay before changing the durable state.
struct Page {
    snapshots: BTreeMap<String, Value>,
    cursor: i64,
    applied: usize,
    has_more: bool,
}

fn stage(state: &State, page: &Value) -> Result<Page, Fault> {
    let changes = page["changes"]
        .as_array()
        .ok_or_else(|| Fault::local("invalid_baseline"))?;
    let mut staged = Page {
        snapshots: BTreeMap::new(),
        cursor: state.cursor,
        applied: changes.len(),
        has_more: page["has_more"] == true,
    };
    for change in changes {
        let sequence = change["sequence"]
            .as_i64()
            .ok_or_else(|| Fault::local("invalid_baseline"))?;
        let kind = change["entity_type"]
            .as_str()
            .ok_or_else(|| Fault::local("invalid_baseline"))?;
        let snapshot = &change[kind];
        if Some(sequence) != staged.cursor.checked_add(1) || !valid(kind, snapshot) {
            return Err(Fault::local("invalid_baseline"));
        }
        let key = format!("{kind}:{}", snapshot["id"].as_str().unwrap());
        let expected = staged
            .snapshots
            .get(&key)
            .or_else(|| state.snapshots.get(&key))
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
        staged.snapshots.insert(key, checkpoint);
        staged.cursor = sequence;
    }
    if page["next_cursor"] != staged.cursor
        || !page["has_more"].is_boolean()
        || !page["high_watermark"]
            .as_i64()
            .is_some_and(|n| n >= staged.cursor)
        || (staged.has_more && changes.is_empty())
        || (!staged.has_more && page["high_watermark"] != staged.cursor)
    {
        return Err(Fault::local("invalid_baseline"));
    }
    Ok(staged)
}

// Persist each validated page before acknowledging its cursor, and run
// cross-object link checks after the complete snapshot stream is applied.
impl Session {
    pub(in crate::mcp) async fn sync_baseline(
        &mut self,
        arguments: &Value,
    ) -> Result<Value, Fault> {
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
            let staged = stage(&self.journal.state, &page)?;
            // Validation only owns this page's updates. Keep the existing cache
            // in place; no complete-state clone is needed for atomic validation.
            self.journal.state.snapshots.extend(staged.snapshots);
            self.journal.state.cursor = staged.cursor;
            applied += staged.applied;
            // Persist before ACK; reconnect can acknowledge exactly this cursor.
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn page_overlay_checks_repeated_versions_without_copying_or_mutating_saved_snapshots() {
        let mut state = State {
            cursor: 1,
            snapshots: BTreeMap::from([(
                "record:old".into(),
                json!({"id":"old","version":1,"deleted":false,"content":"retained"}),
            )]),
            ..State::default()
        };
        let mut page = json!({"changes":[
            {"sequence":2,"entity_type":"record","record":{"id":"new","version":1,"deleted":false,"content":"first"}},
            {"sequence":3,"entity_type":"record","record":{"id":"new","version":2,"deleted":false,"content":"latest"}},
            {"sequence":4,"entity_type":"record","record":{"id":"old","version":2,"deleted":true,"content":null}}
        ],"next_cursor":4,"has_more":false,"high_watermark":4});
        page["changes"][1]["record"]["version"] = json!(3);
        assert_eq!(
            stage(&state, &page).err().unwrap().code,
            "invalid_baseline_version"
        );
        assert_eq!(state.cursor, 1);
        assert_eq!(state.snapshots.len(), 1);
        assert_eq!(state.snapshots["record:old"]["content"], "retained");
        page["changes"][1]["record"]["version"] = json!(2);
        let staged = stage(&state, &page).unwrap_or_else(|fault| panic!("{}", fault.code));
        assert_eq!(staged.applied, 3);
        assert_eq!(staged.snapshots.len(), 2);
        assert_eq!(state.cursor, 1);
        assert_eq!(state.snapshots.len(), 1);
        state.snapshots.extend(staged.snapshots);
        state.cursor = staged.cursor;
        assert_eq!(state.cursor, 4);
        assert_eq!(state.snapshots["record:new"]["content"], "latest");
        assert_eq!(state.snapshots["record:old"]["deleted"], true);
        let empty = json!({"changes":[],"next_cursor":4,"has_more":false,"high_watermark":4});
        assert!(
            stage(&state, &empty)
                .unwrap_or_else(|fault| panic!("{}", fault.code))
                .snapshots
                .is_empty()
        );
    }
}
