//! Rebuild and compare one search projection at a time, without retaining mailbox bodies.
use super::ErrorContext;
use crate::modules::mail::{self, Data, MessageData, Snapshot};
use rusqlite::{Connection, Statement};
use serde_json::Value;
use std::collections::BTreeMap;

const MISMATCH: &str = "mail search differs from saved message content";

pub(super) fn validate(c: &Connection, objects: &BTreeMap<String, Snapshot>) -> Result<(), String> {
    // SQLite BINARY ordering matches the BTreeMap's UTF-8 byte ordering.
    let mut query = c
        .prepare("SELECT object_id,text FROM mail_message_search ORDER BY object_id COLLATE BINARY")
        .context("cannot inspect mail search")?;
    let mut rows = query.query([]).context("cannot read mail search")?;
    let mut bodies = c
        .prepare("SELECT bytes FROM mail_blobs WHERE hash=?1")
        .context("cannot read mail body")?;
    for (id, snapshot) in objects {
        let Some(Data::Message(message)) = &snapshot.data else {
            continue;
        };
        let row = rows
            .next()
            .context("cannot read mail search row")?
            .ok_or(MISMATCH)?;
        let actual_id = row
            .get_ref(0)
            .context("invalid mail search identity")?
            .as_str()
            .context("invalid mail search identity")?;
        let actual_text = row
            .get_ref(1)
            .context("invalid mail search text")?
            .as_str()
            .context("invalid mail search text")?;
        if actual_id != id || actual_text != projection(&mut bodies, message)? {
            return Err(MISMATCH.into());
        }
    }
    if rows
        .next()
        .context("cannot read mail search row")?
        .is_some()
    {
        return Err(MISMATCH.into());
    }
    Ok(())
}

fn projection(bodies: &mut Statement<'_>, message: &MessageData) -> Result<String, String> {
    let body = if let Some(body) = &message.body {
        let mut rows = bodies
            .query([&body.hash])
            .context("cannot read mail body")?;
        let row = rows
            .next()
            .context("cannot read mail body")?
            .ok_or("cannot read mail body")?;
        let bytes = row
            .get_ref(0)
            .context("cannot read mail body")?
            .as_blob()
            .context("cannot read mail body")?;
        serde_json::from_slice::<Value>(bytes).context("invalid stored mail body")?
    } else {
        Value::Null
    };
    Ok(mail::storage::search_text(message, &body))
}

#[cfg(test)]
mod tests;
