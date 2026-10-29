//! Exact storage JSON and public snapshot conversion. No SQL or business rules.
use super::super::{
    model::{Data, Snapshot},
    money::{self, Money},
};
use serde_json::Value;
// Storage JSON contains signed i64 units. Public snapshots use decimal strings.
pub(in crate::modules::finance) fn convert(
    v: &mut Value,
    store: bool,
) -> Result<(), rusqlite::Error> {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                if ["initial", "amount", "limit"].contains(&k.as_str()) {
                    *v = if store {
                        Value::from(
                            Money::parse(v.as_str().ok_or(rusqlite::Error::InvalidQuery)?)
                                .map_err(|_| rusqlite::Error::InvalidQuery)?
                                .0,
                        )
                    } else {
                        Value::from(money::exact(i128::from(
                            v.as_i64().ok_or(rusqlite::Error::InvalidQuery)?,
                        )))
                    };
                } else {
                    convert(v, store)?;
                }
            }
        }
        Value::Array(a) => {
            for v in a {
                convert(v, store)?;
            }
        }
        _ => {}
    }
    Ok(())
}
pub(in crate::modules::finance) fn storage_data(data: &Data) -> Result<String, rusqlite::Error> {
    let mut v = serde_json::to_value(data).map_err(|_| rusqlite::Error::InvalidQuery)?;
    convert(&mut v, true)?;
    serde_json::to_string(&v).map_err(|_| rusqlite::Error::InvalidQuery)
}
pub(in crate::modules::finance) fn encode_snapshot(
    s: &Snapshot,
) -> Result<String, rusqlite::Error> {
    let mut v = serde_json::to_value(s).map_err(|_| rusqlite::Error::InvalidQuery)?;
    convert(&mut v, true)?;
    serde_json::to_string(&v).map_err(|_| rusqlite::Error::InvalidQuery)
}
pub(crate) fn decode_snapshot(encoded: &str) -> Result<Snapshot, rusqlite::Error> {
    let mut v: Value = serde_json::from_str(encoded).map_err(|_| rusqlite::Error::InvalidQuery)?;
    convert(&mut v, false)?;
    serde_json::from_value(v).map_err(|_| rusqlite::Error::InvalidQuery)
}
