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
        let (state, compacted) = if exists {
            let mut state: State =
                serde_json::from_slice(&private_fs::read(&path, 256 * 1024 * 1024)?)
                    .map_err(|_| "invalid_adapter_state")?;
            if state.format != 1 || state.binding != binding || state.digest()? != state.integrity {
                return Err("adapter_state_binding_mismatch".into());
            }
            // Verify the original journal before rewriting a legacy full vault
            // snapshot. Network validation still runs before any bytes are dropped.
            let compacted = state.compact_vault_snapshots()?;
            if !state.valid()
                || state
                    .pending
                    .as_ref()
                    .is_some_and(|key| !state.operations.contains_key(key))
            {
                return Err("adapter_state_binding_mismatch".into());
            }
            (state, compacted)
        } else {
            (
                State {
                    format: 1,
                    binding,
                    ..State::default()
                },
                false,
            )
        };
        let journal = Self {
            directory: directory.to_owned(),
            _lock: lock,
            state,
        };
        if !exists || compacted {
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

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde_json::json;

    #[test]
    fn vault_cache_compaction_keeps_wire_validation_separate_and_preserves_other_domains() {
        let header = json!({"id":"vault-header","kind":"header","version":1,"deleted":false,"data":{
            "format":1,"vault_id":"fixture-vault","key_id":"fixture-key",
            "kdf":{"name":"PBKDF2","hash":"SHA-256","iterations":600000,"salt":STANDARD.encode([0;16])},
            "wrap":{"iv":STANDARD.encode([1;12]),"ciphertext":STANDARD.encode([2;48])}}});
        let item = json!({"id":"fixture-item","kind":"item","version":1,"deleted":false,"data":{
            "format":1,"vault_id":"fixture-vault","key_id":"fixture-key","revision_id":"fixture-revision",
            "iv":STANDARD.encode([3;12]),"ciphertext":STANDARD.encode(vec![4;65_552])}});
        let record =
            json!({"id":"ordinary","version":1,"deleted":false,"content":"ordinary domain"});
        let mut state = State {
            snapshots: BTreeMap::from([
                ("vault:vault-header".into(), header.clone()),
                ("vault:fixture-item".into(), item.clone()),
                ("record:ordinary".into(), record.clone()),
            ]),
            ..State::default()
        };
        let old_digest = state.digest().unwrap();
        assert!(state.compact_vault_snapshots().unwrap());
        assert!(state.valid());
        assert_ne!(state.digest().unwrap(), old_digest);
        assert_eq!(state.snapshots["record:ordinary"], record);
        assert!(!state.compact_vault_snapshots().unwrap());
        for id in ["vault:vault-header", "vault:fixture-item"] {
            let metadata = &state.snapshots[id];
            assert!(super::super::baseline::valid_cached("vault", metadata));
            assert!(!super::super::baseline::valid("vault", metadata));
            assert!(metadata.to_string().len() < 512);
            assert!(metadata.get("data").is_none());
            assert_eq!(metadata["vault_id"], "fixture-vault");
            assert_eq!(metadata["key_id"], "fixture-key");
        }
        let mut invalid = item;
        invalid["data"]["iv"] = json!("invalid");
        assert!(super::super::baseline::compact_vault(&invalid).is_none());
        let mut mixed = state.snapshots["vault:fixture-item"].clone();
        mixed["ciphertext"] = json!("not allowed in metadata");
        assert!(!super::super::baseline::valid_cached("vault", &mixed));
        assert!(super::super::baseline::compact_vault(&mixed).is_none());
        let tombstone =
            json!({"id":"removed-item","kind":"item","version":2,"deleted":true,"data":null});
        let metadata = super::super::baseline::compact_vault(&tombstone).unwrap();
        assert!(super::super::baseline::valid_cached("vault", &metadata));
        assert!(metadata["vault_id"].is_null() && metadata["key_id"].is_null());
    }
}
