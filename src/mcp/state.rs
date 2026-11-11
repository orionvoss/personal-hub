//! Private adapter journal/cache, never a second business authority or SQLite path.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, fs::File, path::PathBuf};

mod integrity;
mod journal;
#[cfg(test)]
mod tests;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Frozen {
    pub tool: String,
    pub arguments: Value,
    pub generation: String,
    pub method: String,
    pub path: String,
    pub body: String,
    pub outcome: Option<Value>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    pub format: u8,
    pub integrity: String,
    pub binding: String,
    pub generation: Option<String>,
    pub device_id: Option<String>,
    pub stopped: Option<String>,
    pub cursor: i64,
    pub baseline_complete: bool,
    pub snapshots: BTreeMap<String, Value>,
    pub pending: Option<String>,
    pub operations: BTreeMap<String, Frozen>,
    #[serde(default)]
    pub drafts: BTreeMap<String, Value>,
}
impl State {
    fn compact_vault_snapshots(&mut self) -> Result<bool, String> {
        let mut changed = false;
        for (key, snapshot) in &mut self.snapshots {
            if key.starts_with("vault:") && !super::baseline::valid_cached("vault", snapshot) {
                *snapshot = super::baseline::compact_vault(snapshot)
                    .ok_or("invalid_adapter_vault_cache")?;
                changed = true;
            }
        }
        Ok(changed)
    }

    fn valid(&self) -> bool {
        if self.cursor < 0
            || self
                .generation
                .as_ref()
                .is_some_and(|g| !crate::core::sync::valid_generation(g))
            || self
                .device_id
                .as_ref()
                .is_some_and(|id| !crate::core::identity::valid_id(id))
            || self.generation.is_some() != self.device_id.is_some()
            || (self.baseline_complete && self.generation.is_none())
        {
            return false;
        }
        let unconfirmed: Vec<_> = self
            .operations
            .iter()
            .filter(|(_, op)| op.outcome.is_none())
            .map(|(key, _)| key.as_str())
            .collect();
        if unconfirmed != self.pending.as_deref().into_iter().collect::<Vec<_>>() {
            return false;
        }
        self.drafts.iter().all(|(key, d)| {
            d["arguments"]["request_id"] == key.as_str()
                && d["tool"].is_string()
                && d["generation"].as_str() == self.generation.as_deref()
        }) && self.operations.iter().all(|(key, op)| {
            op.arguments["request_id"] == key.as_str()
                && self.generation.as_deref() == Some(op.generation.as_str())
                && serde_json::from_str::<Value>(&op.body).is_ok_and(|body| {
                    match op.tool.as_str() {
                        "conflict_decide" => body["decision_id"] == key.as_str(),
                        "conflict_apply" => body["decision_id"] == op.arguments["decision_id"],
                        _ => body["request_id"] == key.as_str(),
                    }
                })
        }) && self.snapshots.iter().all(|(key, snapshot)| {
            key.split_once(':').is_some_and(|(kind, id)| {
                snapshot["id"] == id && super::baseline::valid_cached(kind, snapshot)
            })
        })
    }
}

pub(super) struct Journal {
    directory: PathBuf,
    _lock: File,
    pub state: State,
}
