//! Generation guard and typed change projections.
mod changes;
pub(crate) mod http;

pub(crate) use changes::{MODULE_EXPR, module_high};

#[cfg(test)]
pub(crate) use changes::module_select_sql;

use crate::core::{http::ApiError, identity::OwnerContext};
use rusqlite::Row;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Module {
    Time,
    Finance,
    Material,
    Mail,
}

impl Module {
    pub(crate) const ALL: &[Self] = &[Self::Time, Self::Finance, Self::Material, Self::Mail];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Time => "time",
            Self::Finance => "finance",
            Self::Material => "material",
            Self::Mail => "mail",
        }
    }
}

pub(crate) struct EntityAdapter {
    pub(crate) entity_type: &'static str,
    pub(crate) scope: Module,
    pub(crate) request_table: &'static str,
    /// Sync-history columns contributed by this entity.
    pub(crate) sync_columns: &'static [&'static str],
    pub(crate) decode_sync_row: fn(&Row<'_>) -> rusqlite::Result<Value>,
    pub(crate) receipt_sequence_sql: Option<&'static [&'static str]>,
}

pub(crate) fn find_entity(
    entities: &'static [&'static EntityAdapter],
    kind: &str,
) -> Option<&'static EntityAdapter> {
    entities.iter().copied().find(|e| e.entity_type == kind)
}

const PROTOCOL_HEADER: &str = "x-personal-hub-sync-protocol";
pub(crate) const PROTOCOL: u8 = 16;
const GENERATION_HEADER: &str = "x-personal-hub-generation";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pull {
    #[serde(default)]
    after: i64,
    #[serde(default)]
    current: bool,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    100
}

pub(crate) fn valid_generation(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

// This runs after authentication and before body/cursor parsing or cache lookup.
pub(crate) fn check_generation(
    headers: &axum::http::HeaderMap,
    device: &OwnerContext,
) -> Result<(), ApiError> {
    let mut values = headers.get_all(GENERATION_HEADER).iter();
    let value = values
        .next()
        .ok_or_else(|| ApiError::bad_request("sync_generation_required"))?;
    let value = value
        .to_str()
        .map_err(|_| ApiError::bad_request("invalid_sync_generation"))?;
    if values.next().is_some() || !valid_generation(value) {
        return Err(ApiError::bad_request("invalid_sync_generation"));
    }
    if value != device.sync_generation {
        return Err(ApiError::conflict("sync_generation_mismatch"));
    }
    let mut protocol = headers.get_all(PROTOCOL_HEADER).iter();
    if protocol.next().and_then(|value| value.to_str().ok()) != Some(PROTOCOL.to_string().as_str())
        || protocol.next().is_some()
    {
        return Err(ApiError::conflict("sync_protocol_upgrade_required"));
    }
    Ok(())
}

pub(crate) fn check_receipt(
    tx: &rusqlite::Transaction<'_>,
    kind: &str,
    owner: &str,
    key: &str,
) -> Result<(), ApiError> {
    if tx.query_row("SELECT EXISTS(SELECT 1 FROM expired_requests WHERE domain=?1 AND receipt_namespace=?2 AND request_id=?3)",(kind,owner,key),|r|r.get::<_,bool>(0))? {
        return Err(ApiError::conflict("receipt_expired"));
    }
    Ok(())
}
