//! Durable journal loading and publication.
use super::{Journal, State};
use crate::mcp::private_fs;
use std::path::Path;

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
