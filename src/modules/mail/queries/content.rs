use super::super::{Data, storage};
use crate::core::http::{ApiError, Reply};
use rusqlite::Connection;
use serde_json::json;

pub(crate) fn content(c: &Connection, id: &str) -> Result<Reply, ApiError> {
    let s = storage::load(c, id)?.ok_or_else(|| ApiError::not_found("mail_object_not_found"))?;
    let Some(Data::Message(d)) = &s.data else {
        return Err(ApiError::bad_request("mail_kind_mismatch"));
    };
    let body = if let Some(r) = &d.body {
        serde_json::from_slice::<serde_json::Value>(&storage::blob(c, &r.hash)?)
            .map_err(|_| ApiError::internal())?
    } else {
        json!({"text":"","html":""})
    };
    Ok(Reply::ok(
        json!({"mail":s,"content":body,"sequence":storage::high(c)?}),
    ))
}
