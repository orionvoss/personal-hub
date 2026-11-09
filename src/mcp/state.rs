//! Private adapter journal/cache, never a second business authority or SQLite path.
use super::private_fs;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    path::{Path, PathBuf},
};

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
    fn digest(&self) -> Result<String, String> {
        let mut copy = self.clone();
        copy.integrity.clear();
        let bytes = serde_json::to_vec(&copy).map_err(|_| "invalid_adapter_state")?;
        Ok(Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect())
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
                snapshot["id"] == id && super::baseline::valid(kind, snapshot)
            })
        })
    }
}

pub(super) struct Journal {
    directory: PathBuf,
    _lock: File,
    pub state: State,
}

impl Journal {
    pub fn open(
        directory: &Path,
        binding: String,
        _directory_guard: &private_fs::DirectoryLock,
        in_use: &str,
    ) -> Result<Self, String> {
        let marker = directory.join("adapter.lock");
        let path = directory.join("state.json");
        let exists = private_fs::exists(&path)?;
        if private_fs::exists(&marker)? && !exists {
            return Err("adapter_state_missing_unknown_results".into());
        }
        let lock = private_fs::lock_file(&marker, in_use)?;
        let state = if exists {
            let state: State = serde_json::from_slice(&private_fs::read(&path, 256 * 1024 * 1024)?)
                .map_err(|_| "invalid_adapter_state")?;
            if state.format != 1
                || state.binding != binding
                || state.digest()? != state.integrity
                || !state.valid()
                || state
                    .pending
                    .as_ref()
                    .is_some_and(|key| !state.operations.contains_key(key))
            {
                return Err("adapter_state_binding_mismatch".into());
            }
            state
        } else {
            State {
                format: 1,
                binding,
                ..State::default()
            }
        };
        let journal = Self {
            directory: directory.to_owned(),
            _lock: lock,
            state,
        };
        if !exists {
            journal.save()?;
        }
        Ok(journal)
    }

    pub fn save(&self) -> Result<(), String> {
        let mut state = self.state.clone();
        state.integrity = state.digest()?;
        private_fs::publish(&self.directory, "state.json", &state, "journal_unavailable")
    }
}
