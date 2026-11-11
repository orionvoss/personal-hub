//! Mail object reads, bounded metadata pages and separately loaded content.
mod content;
mod list;
mod messages;
#[cfg(test)]
mod tests;

pub(crate) use content::content;
#[cfg(test)]
pub(crate) use list::LIST_SQL;
pub(crate) use list::{List, list};

use super::storage;
use crate::core::{
    http::{ApiError, Reply},
    identity::valid_id,
};
use rusqlite::Connection;
use serde_json::json;

pub(crate) fn read(c: &Connection, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_mail_id"));
    }
    let s = storage::load(c, id)?.ok_or_else(|| ApiError::not_found("mail_object_not_found"))?;
    Ok(Reply::ok(json!({"mail":s,"sequence":storage::high(c)?})))
}
