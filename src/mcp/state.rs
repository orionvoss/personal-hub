//! Private adapter journal/cache, never a second business authority or SQLite path.
use super::private_fs;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, BufWriter, Write},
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

    // Hash the existing JSON representation without copying the journal or its bytes.
    pub(super) fn digest(&mut self) -> Result<String, String> {
        // Preserve field order and the empty integrity field used by format 1.
        // Buffer JSON's small tokens before hashing, with bounded extra memory.
        let mut writer = BufWriter::with_capacity(64 * 1024, HashWriter(Sha256::new()));
        let previous = std::mem::take(&mut self.integrity);
        let result = serde_json::to_writer(&mut writer, &*self);
        self.integrity = previous;
        result.map_err(|_| "invalid_adapter_state")?;
        let hash = writer
            .into_inner()
            .map_err(|_| "invalid_adapter_state")?
            .0
            .finalize();
        Ok(hash.iter().map(|b| format!("{b:02x}")).collect())
    }
}

struct HashWriter(Sha256);

impl Write for HashWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) const CURRENT_FORMAT: u8 = 2;

pub(super) struct Journal {
    directory: PathBuf,
    _lock: File,
    pub state: State,
}

// Durable journal loading and publication.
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
            if state.format != CURRENT_FORMAT
                || state.binding != binding
                || state.digest()? != state.integrity
            {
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
                    format: CURRENT_FORMAT,
                    binding,
                    ..State::default()
                },
                false,
            )
        };
        let mut journal = Self {
            directory: directory.to_owned(),
            _lock: lock,
            state,
        };
        if !exists || compacted {
            journal.save()?;
        }
        Ok(journal)
    }

    pub fn save(&mut self) -> Result<(), String> {
        let digest = self.state.digest()?;
        let previous = std::mem::replace(&mut self.state.integrity, digest);
        let result = private_fs::publish(
            &self.directory,
            "state.json",
            &self.state,
            "journal_unavailable",
        );
        // Preserve the previous in-memory marker on success and failure, as when
        // saving a copy. A failed publication still poisons the owning Session.
        self.state.integrity = previous;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde_json::json;

    fn legacy_digest(state: &State) -> String {
        let mut copy = state.clone();
        copy.integrity.clear();
        Sha256::digest(serde_json::to_vec(&copy).unwrap())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    #[test]
    fn streaming_digest_matches_format_one_and_preserves_state() {
        let populated = State {
            format: 1,
            integrity: "previous integrity must not enter the digest".into(),
            binding: "fixture binding / \"资料\"\n".into(),
            generation: Some("fixture-generation".into()),
            device_id: Some("fixture-device".into()),
            stopped: Some("fixture-stop".into()),
            cursor: 42,
            baseline_complete: true,
            snapshots: BTreeMap::from([
                (
                    "z:last".into(),
                    json!({"nested":[null,false,0,-1,1.25],"escape":"\t\r\n\"\\\u{0000}"}),
                ),
                (
                    "a:first".into(),
                    json!({"content":"跨过缓冲边界".repeat(16_384)}),
                ),
            ]),
            pending: Some("pending".into()),
            operations: BTreeMap::from([
                (
                    "pending".into(),
                    Frozen {
                        tool: "record_create".into(),
                        arguments: json!({"request_id":"pending","content":"本机草稿"}),
                        generation: "fixture-generation".into(),
                        method: "POST".into(),
                        path: "/records".into(),
                        body: "{\"request_id\":\"pending\"}".into(),
                        outcome: None,
                    },
                ),
                (
                    "complete".into(),
                    Frozen {
                        tool: "record_create".into(),
                        arguments: json!({"request_id":"complete"}),
                        generation: "fixture-generation".into(),
                        method: "POST".into(),
                        path: "/records".into(),
                        body: "{\"request_id\":\"complete\"}".into(),
                        outcome: Some(json!({"sequence":42,"record":{"id":"first"}})),
                    },
                ),
            ]),
            drafts: BTreeMap::from([(
                "draft".into(),
                json!({"tool":"record_create","arguments":{"request_id":"draft","content":"待核对"}}),
            )]),
        };
        for mut state in [State::default(), populated] {
            let before = serde_json::to_vec(&state).unwrap();
            let expected = legacy_digest(&state);
            assert_eq!(state.digest().unwrap(), expected);
            assert_eq!(state.digest().unwrap(), expected);
            assert_eq!(serde_json::to_vec(&state).unwrap(), before);
        }
    }

    #[test]
    fn journal_save_preserves_memory_on_success_and_failure_and_reopens_legacy_bytes() {
        let temporary = tempfile::tempdir().unwrap();
        let directory = temporary.path().join("state");
        private_fs::create_directory(&directory).unwrap();
        let guard = private_fs::lock_directory(&directory, "fixture_in_use").unwrap();
        let binding = "fixture-binding";
        let mut journal =
            Journal::open(&directory, binding.into(), &guard, "fixture_in_use").unwrap();
        let original: State = serde_json::from_slice(
            &private_fs::read(&directory.join("state.json"), 1024 * 1024).unwrap(),
        )
        .unwrap();
        journal.state.integrity = original.integrity;
        journal.state.snapshots.insert(
            "record:ordinary".into(),
            json!({"id":"ordinary","version":1,"deleted":false,"content":"本机内容"}),
        );
        let memory_before = serde_json::to_vec(&journal.state).unwrap();
        let mut expected = journal.state.clone();
        expected.integrity = legacy_digest(&expected);
        let expected_bytes = serde_json::to_vec(&expected).unwrap();

        journal.save().unwrap();
        assert_eq!(serde_json::to_vec(&journal.state).unwrap(), memory_before);
        assert_eq!(
            private_fs::read(&directory.join("state.json"), 1024 * 1024).unwrap(),
            expected_bytes
        );

        // Fail publication before it can replace the valid journal. The original
        // digest marker and all caller mutations must remain available to Session.
        journal.state.cursor = 1;
        let memory_before_failure = serde_json::to_vec(&journal.state).unwrap();
        journal.directory = temporary.path().join("missing");
        assert_eq!(journal.save().unwrap_err(), "journal_unavailable");
        assert_eq!(
            serde_json::to_vec(&journal.state).unwrap(),
            memory_before_failure
        );
        assert_eq!(
            private_fs::read(&directory.join("state.json"), 1024 * 1024).unwrap(),
            expected_bytes
        );
        drop(journal);
        let reopened = Journal::open(&directory, binding.into(), &guard, "fixture_in_use").unwrap();
        assert_eq!(serde_json::to_vec(&reopened.state).unwrap(), expected_bytes);
    }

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
