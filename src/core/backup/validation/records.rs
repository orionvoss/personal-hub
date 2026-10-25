use super::super::error::Context;
use crate::core::{identity::valid_id, sync};
use rusqlite::Connection;
use serde_json::{Value, json};

fn record_at(connection: &Connection, id: &str, version: i64) -> Result<Value, String> {
    connection.query_row(
        "SELECT record_id, version, deleted, content FROM sync_changes WHERE record_id=?1 AND version=?2",
        (id, version), |row| Ok(json!({
            "id": row.get::<_, String>(0)?, "version": row.get::<_, i64>(1)?,
            "deleted": row.get::<_, bool>(2)?, "content": row.get::<_, Option<String>>(3)?
        })),
    ).context("cached result does not match retained change history")
}

pub(super) fn validate(connection: &Connection) -> Result<(), String> {
    let mut statement = connection.prepare(
        "SELECT device_id, request_id, request_json, response_status, response_json FROM sync_requests"
    ).context("cannot inspect idempotency history")?;
    let mut rows = statement
        .query([])
        .context("cannot read idempotency history")?;
    while let Some(row) = rows.next().context("cannot read idempotency row")? {
        let device: String = row.get(0).context("invalid cached device")?;
        let key: String = row.get(1).context("invalid cached request ID")?;
        let request_json: String = row.get(2).context("invalid cached request")?;
        let status: u16 = row.get(3).context("invalid cached status")?;
        let response_json: String = row.get(4).context("invalid cached result")?;
        let request: sync::Push =
            serde_json::from_str(&request_json).context("invalid cached request format")?;
        let response: Value =
            serde_json::from_str(&response_json).context("invalid cached result format")?;
        if !valid_id(&device)
            || !valid_id(&key)
            || request.request_id != key
            || !valid_id(&request.record_id)
            || request.base_version < 0
            || matches!(&request.operation, sync::Operation::Put { content } if content.len()>8192)
        {
            return Err("invalid idempotency request fields".to_owned());
        }
        if status == 200 {
            let sequence = response["sequence"]
                .as_i64()
                .filter(|sequence| *sequence > 0)
                .ok_or("invalid cached success sequence")?;
            let (id, version, source): (String, i64, String) = connection
                .query_row(
                    "SELECT record_id, version, device_id FROM sync_changes WHERE sequence=?1",
                    [sequence],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .context("cached success is missing its atomic change")?;
            let next = request
                .base_version
                .checked_add(1)
                .ok_or("invalid cached base version")?;
            let (deleted, content) = match &request.operation {
                sync::Operation::Put { content } => (false, Some(content.as_str())),
                sync::Operation::Delete {} => (true, None),
            };
            let expected =
                json!({"id": id, "version": version, "deleted": deleted, "content": content});
            if source != device
                || id != request.record_id
                || version != next
                || expected != record_at(connection, &id, version)?
                || response != json!({"record": expected, "sequence": sequence})
            {
                return Err("cached success, request and change history disagree".to_owned());
            }
        } else if status == 409 {
            let current = response
                .get("current")
                .ok_or("cached conflict is missing current record")?;
            let code = response["error"]
                .as_str()
                .ok_or("invalid cached conflict code")?;
            let valid_conflict = if current.is_null() {
                code == "version_conflict"
                    && (request.base_version != 0
                        || matches!(request.operation, sync::Operation::Delete {}))
            } else {
                let version = current["version"]
                    .as_i64()
                    .filter(|version| *version > 0)
                    .ok_or("invalid cached conflict version")?;
                if current != &record_at(connection, &request.record_id, version)? {
                    return Err("cached conflict differs from retained history".to_owned());
                }
                match code {
                    "record_deleted" => current["deleted"] == true,
                    "version_conflict" => {
                        current["deleted"] == false && version != request.base_version
                    }
                    _ => false,
                }
            };
            if !valid_conflict || response != json!({"error": code, "current": current}) {
                return Err("cached conflict and request disagree".to_owned());
            }
        } else {
            return Err("unsupported cached response status".to_owned());
        }
    }
    Ok(())
}
