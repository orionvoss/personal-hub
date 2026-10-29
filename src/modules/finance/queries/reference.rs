//! Read metadata and exact amount response presentation.
use super::super::{money, rules};
use crate::{core::http::ApiError, modules::time::dates};
use rusqlite::Connection;
use serde_json::{Value, json};
pub(in crate::modules::finance) fn high(c: &Connection) -> Result<i64, ApiError> {
    Ok(c.query_row(
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
        [],
        |r| r.get(0),
    )?)
}
pub(in crate::modules::finance) fn reference() -> Value {
    let at = dates::utc(std::time::SystemTime::now().into());
    json!({"as_of":at,"today":rules::today(&at).expect("current date"),"time_zone":rules::ZONE})
}
pub(in crate::modules::finance) fn amount(n: i128) -> Value {
    json!({"exact":money::exact(n),"display":money::display(n)})
}
