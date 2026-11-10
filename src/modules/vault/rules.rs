use super::{
    Data, HEADER_ID, HeaderData, ItemData, Kind, MAX_ITEMS, Mutation, Operation, Snapshot,
};
use crate::core::identity::valid_id;
use base64::{Engine, engine::general_purpose::STANDARD};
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
