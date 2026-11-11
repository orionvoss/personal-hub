//! Validate network snapshots and the compact private vault checkpoint.
use crate::{
    core::identity::valid_id,
    modules::{
        finance::Snapshot,
        time::{events::Event, recurrence::Series, todos::Todo},
    },
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
