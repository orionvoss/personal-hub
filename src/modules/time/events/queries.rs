use super::model::Event;
use crate::core::{
    http::{ApiError, Reply},
    identity::valid_id,
};
use rusqlite::{OptionalExtension, Row, Transaction};
use serde_json::json;

impl Event {
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let encoded: Option<String> = row.get(3)?;
        let data = encoded
            .map(|s| {
                serde_json::from_str(&s).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        3,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })
            })
            .transpose()?;
        Ok(Self {
            id: row.get(0)?,
            version: row.get(1)?,
            deleted: row.get(2)?,
            data,
        })
    }
}
pub(super) fn read(tx: &Transaction<'_>, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_event_id"));
    }
    let event = tx
        .query_row(
            "SELECT id,version,deleted,data FROM events WHERE id=?1 AND deleted=0",
            [id],
            Event::from_row,
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found("event_not_found"))?;
    Ok(Reply::ok(json!({"event":event})))
}
