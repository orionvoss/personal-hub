//! Opaque client-encrypted objects. The server never decrypts vault data.
pub(crate) mod http;
pub(crate) mod page;
pub(crate) mod validation;

#[cfg(target_os = "linux")]
pub(crate) const BACKUP_DOMAIN: crate::core::backup::BackupDomain =
    crate::core::backup::BackupDomain {
        validate: validation::validate,
        extra_receipt_sequences: |_| &[],
        extra_client_activity: |_| &[],
    };

#[cfg(test)]
pub(crate) use http::LIST_SQL;

use crate::core::identity::valid_id;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};

pub(crate) const HEADER_ID: &str = "vault-header";
pub(crate) const MAX_ITEMS: i64 = 10_000;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Header,
    Item,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Kdf {
    pub(crate) name: String,
    pub(crate) hash: String,
    pub(crate) iterations: u32,
    pub(crate) salt: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct WrappedKey {
    pub(crate) iv: String,
    pub(crate) ciphertext: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct HeaderData {
    pub(crate) format: u8,
    pub(crate) vault_id: String,
    pub(crate) key_id: String,
    pub(crate) kdf: Kdf,
    pub(crate) wrap: WrappedKey,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct ItemData {
    pub(crate) format: u8,
    pub(crate) vault_id: String,
    pub(crate) key_id: String,
    pub(crate) revision_id: String,
    pub(crate) iv: String,
    pub(crate) ciphertext: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub(crate) enum Data {
    Header(HeaderData),
    Item(ItemData),
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub(crate) id: String,
    pub(crate) kind: Kind,
    pub(crate) version: i64,
    pub(crate) deleted: bool,
    pub(crate) data: Option<Data>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mutation {
    pub(crate) request_id: String,
    pub(crate) vault_object_id: String,
    pub(crate) base_version: i64,
    pub(crate) operation: Operation,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    Initialize { data: HeaderData },
    Rewrap { data: HeaderData },
    Put { data: ItemData },
    Delete {},
}

pub(crate) fn sync_canonical(
    value: serde_json::Value,
) -> Result<String, crate::core::http::ApiError> {
    let mut r: Mutation = serde_json::from_value(value)
        .map_err(|_| crate::core::http::ApiError::bad_request("invalid_decision_command"))?;
    r.normalize()
        .map_err(crate::core::http::ApiError::bad_request)?;
    serde_json::to_string(&r).map_err(|_| crate::core::http::ApiError::internal())
}
pub(crate) fn sync_command(
    tx: &rusqlite::Transaction<'_>,
    device: crate::core::identity::Device,
    value: serde_json::Value,
) -> Result<crate::core::http::Reply, crate::core::http::ApiError> {
    http::mutate(
        tx,
        device,
        serde_json::from_value(value)
            .map_err(|_| crate::core::http::ApiError::bad_request("invalid_decision_command"))?,
    )
}

fn decode_sync_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<serde_json::Value> {
    let encoded: String = row.get("vault_data")?;
    let snapshot: Snapshot =
        serde_json::from_str(&encoded).map_err(|_| rusqlite::Error::InvalidQuery)?;
    if !snapshot.valid()
        || snapshot.id != row.get::<_, String>("vault_id")?
        || snapshot.version != row.get::<_, i64>("version")?
        || snapshot.deleted != row.get::<_, bool>("deleted")?
    {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(serde_json::json!(snapshot))
}

fn local_candidate(base: &serde_json::Value, command: &serde_json::Value) -> serde_json::Value {
    let mut local = crate::core::sync::conflicts::base_candidate("vault_object_id", base, command);
    let op = &command["operation"];
    local["kind"] = serde_json::json!(if command["vault_object_id"].as_str() == Some(HEADER_ID) {
        "header"
    } else {
        "item"
    });
    local["data"] = op.get("data").cloned().unwrap_or(serde_json::Value::Null);
    local["deleted"] = serde_json::json!(op["type"] == "delete");
    local
}

fn validate_current(
    conflict: &crate::core::sync::conflicts::Conflict,
    decision: &crate::core::sync::conflicts::Decision,
    current: &serde_json::Value,
) -> Result<(), crate::core::http::ApiError> {
    use crate::core::http::ApiError;
    if decision.action != "keep_remote" && current["data"].is_object() {
        let candidate = &decision
            .command
            .as_ref()
            .ok_or_else(|| ApiError::bad_request("decision_command_required"))?["operation"]["data"];
        if conflict.entity_id == HEADER_ID {
            if candidate["kdf"]["salt"] == current["data"]["kdf"]["salt"]
                || candidate["wrap"]["iv"] == current["data"]["wrap"]["iv"]
                || candidate["wrap"]["ciphertext"] == current["data"]["wrap"]["ciphertext"]
            {
                return Err(ApiError::bad_request("vault_fresh_wrap_required"));
            }
        } else if decision.action == "recreate"
            && ["revision_id", "iv", "ciphertext"]
                .iter()
                .any(|key| candidate[*key] == current["data"][*key])
        {
            return Err(ApiError::bad_request("vault_reencrypt_required"));
        }
    }
    Ok(())
}

fn validate_decision(
    conflict: &crate::core::sync::conflicts::Conflict,
    decision: &crate::core::sync::conflicts::Decision,
    command: &serde_json::Value,
) -> Result<(), crate::core::http::ApiError> {
    use crate::core::http::ApiError;
    let operation = &command["operation"];
    let recreate = decision.action == "recreate";
    if conflict.entity_id == HEADER_ID {
        if recreate || operation["type"] != "rewrap" {
            return Err(ApiError::bad_request("vault_header_requires_rewrap"));
        }
    } else if recreate && operation["type"] != "put" {
        return Err(ApiError::bad_request("vault_reencrypt_required"));
    }
    // Reject reuse of every known candidate. The server still cannot authenticate AEAD.
    for known in [&conflict.base, &conflict.local, &conflict.remote] {
        validate_current(conflict, decision, known)?;
    }
    Ok(())
}

fn redact_conflict_detail(
    conflict: &crate::core::sync::conflicts::Conflict,
    row: &mut serde_json::Value,
) {
    // The ordinary UI and MCP receive identity/version metadata only.
    for field in ["base", "local", "remote", "current"] {
        let snapshot = &row[field];
        row[field] = if snapshot.is_null() {
            serde_json::Value::Null
        } else {
            serde_json::json!({
                "id": snapshot["id"],
                "kind": snapshot["kind"],
                "version": snapshot["version"],
                "deleted": snapshot["deleted"]
            })
        };
    }
    row["command"] = serde_json::json!({});
    row["decisions"] = serde_json::json!([]);
    row["base_available"] = serde_json::json!(conflict.base_available());
    row["browser_required"] = serde_json::json!(true);
}

pub(crate) const SYNC_ENTITY: crate::core::sync::EntityAdapter = crate::core::sync::EntityAdapter {
    entity_type: "vault",
    scope: crate::core::identity::Scope::Vault,
    min_schema: 18,
    sync_id_column: "vault_id",
    command_id_field: "vault_object_id",
    request_table: "vault_requests",
    sync_columns: &[(18, "vault_id"), (18, "vault_data")],
    decode_sync_row,
    sync_canonical,
    sync_command,
    local_candidate,
    validate_decision: Some(validate_decision),
    validate_current: Some(validate_current),
    recheck_decision_on_apply: true,
    check_backup_decision_current: Some(|conflict| conflict.entity_id == HEADER_ID),
    dedicated_channel_reject: Some("vault_browser_required"),
    redact_conflict_detail: Some(redact_conflict_detail),
    enrich_conflict_detail: None,
    receipt_sequence_sql: None,
};

fn base64_size(value: &str, minimum: usize, maximum: usize) -> bool {
    if value.len() > maximum.div_ceil(3) * 4 {
        return false;
    }
    STANDARD.decode(value).is_ok_and(|bytes| {
        (minimum..=maximum).contains(&bytes.len()) && STANDARD.encode(&bytes) == value
    })
}
impl HeaderData {
    pub(crate) fn valid(&self) -> bool {
        self.format == 1
            && valid_id(&self.vault_id)
            && valid_id(&self.key_id)
            && self.kdf.name == "PBKDF2"
            && self.kdf.hash == "SHA-256"
            && self.kdf.iterations == 600_000
            && base64_size(&self.kdf.salt, 16, 16)
            && base64_size(&self.wrap.iv, 12, 12)
            && base64_size(&self.wrap.ciphertext, 48, 48)
    }
}
impl ItemData {
    pub(crate) fn valid(&self) -> bool {
        self.format == 1
            && valid_id(&self.vault_id)
            && valid_id(&self.key_id)
            && valid_id(&self.revision_id)
            && base64_size(&self.iv, 12, 12)
            && base64_size(&self.ciphertext, 17, 65_552)
    }
    pub(crate) fn matches_header(&self, header: &HeaderData) -> bool {
        self.vault_id == header.vault_id && self.key_id == header.key_id
    }
}
impl Snapshot {
    pub(crate) fn valid(&self) -> bool {
        if !valid_id(&self.id) || self.version < 1 {
            return false;
        }
        match (&self.kind, &self.data) {
            (Kind::Header, Some(Data::Header(d))) => {
                self.id == HEADER_ID && !self.deleted && d.valid()
            }
            (Kind::Item, Some(Data::Item(d))) => self.id != HEADER_ID && !self.deleted && d.valid(),
            (Kind::Item, None) => self.id != HEADER_ID && self.deleted,
            _ => false,
        }
    }
}
impl Mutation {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_id(&self.request_id) || !valid_id(&self.vault_object_id) || self.base_version < 0
        {
            return Err("invalid_vault_mutation");
        }
        let valid = match &self.operation {
            Operation::Initialize { data } => {
                self.vault_object_id == HEADER_ID && self.base_version == 0 && data.valid()
            }
            Operation::Rewrap { data } => {
                self.vault_object_id == HEADER_ID && self.base_version > 0 && data.valid()
            }
            Operation::Put { data } => self.vault_object_id != HEADER_ID && data.valid(),
            Operation::Delete {} => self.vault_object_id != HEADER_ID && self.base_version > 0,
        };
        if valid {
            Ok(())
        } else {
            Err("invalid_vault_mutation")
        }
    }
    /// Object-local transition; validate_context checks the shared header and live count.
    pub(crate) fn apply(&self, current: Option<&Snapshot>) -> Result<Snapshot, &'static str> {
        if current.is_some_and(|s| s.id != self.vault_object_id || !s.valid()) {
            return Err("invalid_vault_snapshot");
        }
        if current.is_some_and(|s| s.deleted) {
            return Err("vault_item_deleted");
        }
        if current.map_or(0, |s| s.version) != self.base_version {
            return Err("version_conflict");
        }
        let (kind, deleted, data) = match &self.operation {
            Operation::Initialize { data } => {
                if current.is_some() {
                    return Err("version_conflict");
                }
                (Kind::Header, false, Some(Data::Header(data.clone())))
            }
            Operation::Rewrap { data } => {
                let Some(Snapshot {
                    data: Some(Data::Header(old)),
                    ..
                }) = current
                else {
                    return Err("version_conflict");
                };
                if data.vault_id != old.vault_id || data.key_id != old.key_id {
                    return Err("vault_identity_mismatch");
                }
                (Kind::Header, false, Some(Data::Header(data.clone())))
            }
            Operation::Put { data } => {
                if let Some(old) = current {
                    let Some(Data::Item(d)) = &old.data else {
                        return Err("vault_identity_mismatch");
                    };
                    if data.vault_id != d.vault_id || data.key_id != d.key_id {
                        return Err("vault_identity_mismatch");
                    }
                }
                (Kind::Item, false, Some(Data::Item(data.clone())))
            }
            Operation::Delete {} => {
                if !current.is_some_and(|s| s.kind == Kind::Item) {
                    return Err("version_conflict");
                }
                (Kind::Item, true, None)
            }
        };
        let next = Snapshot {
            id: self.vault_object_id.clone(),
            kind,
            version: self
                .base_version
                .checked_add(1)
                .ok_or("version_exhausted")?,
            deleted,
            data,
        };
        if !next.valid() {
            return Err("invalid_vault_snapshot");
        }
        Ok(next)
    }
}
/// Called before storing a candidate and by backup history/receipt validation.
pub(crate) fn validate_context(
    candidate: &Snapshot,
    header: Option<&Snapshot>,
    active_item_count: i64,
    current: Option<&Snapshot>,
) -> Result<(), &'static str> {
    if candidate.kind == Kind::Header {
        return Ok(());
    }
    let Some(Snapshot {
        deleted: false,
        data: Some(Data::Header(header)),
        ..
    }) = header
    else {
        return Err("vault_not_initialized");
    };
    if let Some(Data::Item(data)) = &candidate.data {
        if !data.matches_header(header) {
            return Err("vault_identity_mismatch");
        }
        if current.is_none() && active_item_count >= MAX_ITEMS {
            return Err("vault_item_limit");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde_json::json;

    fn header_data() -> HeaderData {
        serde_json::from_value(json!({"format":1,"vault_id":"test-vault","key_id":"test-key","kdf":{"name":"PBKDF2","hash":"SHA-256","iterations":600000,"salt":STANDARD.encode([0u8;16])},"wrap":{"iv":STANDARD.encode([1u8;12]),"ciphertext":STANDARD.encode([2u8;48])}})).unwrap()
    }
    fn item_data() -> ItemData {
        serde_json::from_value(json!({"format":1,"vault_id":"test-vault","key_id":"test-key","revision_id":"test-revision","iv":STANDARD.encode([3u8;12]),"ciphertext":STANDARD.encode([4u8;32])})).unwrap()
    }
    fn mutation(id: &str, base_version: i64, operation: Operation) -> Mutation {
        Mutation {
            request_id: "test-request".into(),
            vault_object_id: id.into(),
            base_version,
            operation,
        }
    }
    fn header() -> Snapshot {
        mutation(
            HEADER_ID,
            0,
            Operation::Initialize {
                data: header_data(),
            },
        )
        .apply(None)
        .unwrap()
    }

    #[test]
    fn fixed_envelope_parameters_and_canonical_base64_are_required() {
        let mut h = header_data();
        assert!(h.valid());
        h.kdf.iterations = 1;
        assert!(!h.valid());
        h = header_data();
        h.kdf.salt.pop();
        assert!(!h.valid());
        h = header_data();
        // Non-zero pad bits must not admit a second spelling of the same bytes.
        h.kdf.salt = "AAAAAAAAAAAAAAAAAAAAAB==".into();
        assert!(!h.valid());
        h = header_data();
        h.wrap.iv = STANDARD.encode([0u8; 13]);
        assert!(!h.valid());
        h = header_data();
        h.wrap.ciphertext = STANDARD.encode([0u8; 47]);
        assert!(!h.valid());
        let mut item = item_data();
        item.ciphertext = STANDARD.encode(vec![0u8; 65_552]);
        assert!(item.valid());
        item.ciphertext = STANDARD.encode(vec![0u8; 65_553]);
        assert!(!item.valid());
        item = item_data();
        item.ciphertext = STANDARD.encode([0u8; 16]);
        assert!(!item.valid());
        let mut encoded = serde_json::to_value(header_data()).unwrap();
        encoded["master_password"] = json!("test-not-a-real-password");
        assert!(serde_json::from_value::<HeaderData>(encoded).is_err());
        let mut encoded = serde_json::to_value(item_data()).unwrap();
        encoded["title"] = json!("must-be-inside-ciphertext");
        assert!(serde_json::from_value::<Data>(encoded).is_err());
    }

    #[test]
    fn header_identity_is_immutable_and_header_cannot_be_deleted() {
        let h = header();
        assert!(h.valid());
        let mut rewrapped = header_data();
        rewrapped.kdf.salt = STANDARD.encode([7u8; 16]);
        let next = mutation(
            HEADER_ID,
            1,
            Operation::Rewrap {
                data: rewrapped.clone(),
            },
        )
        .apply(Some(&h))
        .unwrap();
        assert_eq!(next.version, 2);
        assert!(next.valid());
        rewrapped.key_id = "replacement-key".into();
        assert_eq!(
            mutation(HEADER_ID, 1, Operation::Rewrap { data: rewrapped }).apply(Some(&h)),
            Err("vault_identity_mismatch")
        );
        assert_eq!(
            mutation(
                HEADER_ID,
                0,
                Operation::Initialize {
                    data: header_data()
                }
            )
            .apply(Some(&h)),
            Err("version_conflict")
        );
        assert!(
            mutation(HEADER_ID, 1, Operation::Delete {})
                .normalize()
                .is_err()
        );
        let mut invalid = h;
        invalid.deleted = true;
        invalid.data = None;
        assert!(!invalid.valid());
    }

    #[test]
    fn item_versions_and_tombstones_preserve_independent_identity() {
        let first = mutation("item-a", 0, Operation::Put { data: item_data() })
            .apply(None)
            .unwrap();
        assert_eq!(
            mutation("item-a", 0, Operation::Put { data: item_data() }).apply(Some(&first)),
            Err("version_conflict")
        );
        let mut changed = item_data();
        changed.revision_id = "new-revision".into();
        let second = mutation("item-a", 1, Operation::Put { data: changed })
            .apply(Some(&first))
            .unwrap();
        let deleted = mutation("item-a", 2, Operation::Delete {})
            .apply(Some(&second))
            .unwrap();
        assert!(deleted.valid());
        assert!(deleted.deleted);
        assert!(deleted.data.is_none());
        assert_eq!(
            mutation("item-a", 3, Operation::Put { data: item_data() }).apply(Some(&deleted)),
            Err("vault_item_deleted")
        );
        assert_eq!(
            mutation("item-b", 1, Operation::Put { data: item_data() }).apply(Some(&first)),
            Err("invalid_vault_snapshot")
        );
        let mut changed = item_data();
        changed.vault_id = "other-vault".into();
        assert_eq!(
            mutation("item-a", 1, Operation::Put { data: changed }).apply(Some(&first)),
            Err("vault_identity_mismatch")
        );
    }

    #[test]
    fn items_require_the_confirmed_header_and_limit_only_new_live_objects() {
        let h = header();
        let first = mutation("item-a", 0, Operation::Put { data: item_data() })
            .apply(None)
            .unwrap();
        assert_eq!(
            validate_context(&first, None, 0, None),
            Err("vault_not_initialized")
        );
        assert_eq!(
            validate_context(&first, Some(&h), MAX_ITEMS, None),
            Err("vault_item_limit")
        );
        assert!(validate_context(&first, Some(&h), MAX_ITEMS - 1, None).is_ok());
        let edit = mutation("item-a", 1, Operation::Put { data: item_data() })
            .apply(Some(&first))
            .unwrap();
        assert!(validate_context(&edit, Some(&h), MAX_ITEMS, Some(&first)).is_ok());
        let mut other = header_data();
        other.vault_id = "other-vault".into();
        let other = mutation(HEADER_ID, 0, Operation::Initialize { data: other })
            .apply(None)
            .unwrap();
        assert_eq!(
            validate_context(&first, Some(&other), 0, None),
            Err("vault_identity_mismatch")
        );
        let mut full = first.clone();
        full.version = i64::MAX;
        assert_eq!(
            mutation("item-a", i64::MAX, Operation::Delete {}).apply(Some(&full)),
            Err("version_exhausted")
        );
    }
}
