//! Authentication state and manual candidates are checked against original receipts.
use crate::core::{
    identity::valid_id,
    sync::{self, conflicts},
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use sha2::{Digest, Sha256};
fn invalid() -> String {
    "invalid owner/session/conflict state".into()
}
pub(super) fn validate(c: &Connection) -> Result<(), String> {
    let username: Option<String> = c
        .query_row(
            "SELECT username FROM owner_account WHERE singleton=1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| invalid())?;
    if username.is_some_and(|name| !crate::core::identity::valid_username(&name)) {
        return Err(invalid());
    }
    super::database::no_violations(c, "SELECT abs(count(*)-1) FROM owner_login_limit")?;
    super::database::no_violations(
        c,
        "SELECT count(*) FROM owner_sessions WHERE NOT EXISTS(SELECT 1 FROM owner_account) OR epoch>(SELECT epoch FROM owner_account WHERE singleton=1) OR last_seen<created_at OR expires_at<=created_at",
    )?;
    let ids = c
        .prepare("SELECT id FROM sync_conflicts ORDER BY id")
        .map_err(|_| invalid())?
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|_| invalid())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| invalid())?;
    for id in ids {
        let row = conflicts::get(c, &id).map_err(|_| invalid())?;
        let kind = row["entity_type"].as_str().ok_or_else(invalid)?;
        let client = row["client_id"].as_str().ok_or_else(invalid)?;
        let request = row["request_id"].as_str().ok_or_else(invalid)?;
        let target = row["entity_id"].as_str().ok_or_else(invalid)?;
        let version = row["base_version"].as_i64().ok_or_else(invalid)?;
        if !valid_id(client)
            || !valid_id(request)
            || !valid_id(target)
            || !sync::valid_generation(row["generation"].as_str().ok_or_else(invalid)?)
        {
            return Err(invalid());
        }
        let key = Sha256::digest(format!("conflict-v1\0{client}\0{kind}\0{request}").as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let table = match kind {
            "record" => "sync_requests",
            "todo" => "todo_requests",
            "event" => "event_requests",
            "series" => "series_requests",
            "finance" => "finance_requests",
            _ => return Err(invalid()),
        };
        let receipt=c.query_row(&format!("SELECT request_json,response_json FROM {table} WHERE device_id=?1 AND request_id=?2 AND response_status=409"),(client,request),|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional().map_err(|_|invalid())?.ok_or_else(invalid)?;
        let command: Value = serde_json::from_str(&receipt.0).map_err(|_| invalid())?;
        let response: Value = serde_json::from_str(&receipt.1).map_err(|_| invalid())?;
        let base = conflicts::historical(c, kind, target, Some(version)).map_err(|_| invalid())?;
        if id != key
            || conflicts::entity_id(kind, &command) != Some(target)
            || command["base_version"] != version
            || command["request_id"] != request
            || row["command"] != command
            || row["remote"] != response["current"]
            || row["reason"] != response["error"]
            || row["base"] != base
            || row["local"] != conflicts::local_candidate(kind, &base, &command)
        {
            return Err(invalid());
        }
        let successes: i64 = c
            .query_row(
                "SELECT count(*) FROM sync_decisions WHERE conflict_id=?1 AND result_status=200",
                [&id],
                |r| r.get(0),
            )
            .map_err(|_| invalid())?;
        if (row["resolved"] == true) != (successes > 0) {
            return Err(invalid());
        }
    }
    let decisions=c.prepare("SELECT id,client_id,conflict_id,generation,decision_json,result_status,result_json FROM sync_decisions").map_err(|_|invalid())?.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,Option<u16>>(5)?,r.get::<_,Option<String>>(6)?))).map_err(|_|invalid())?.collect::<rusqlite::Result<Vec<_>>>().map_err(|_|invalid())?;
    for (id, client, conflict, generation, body, status, result) in decisions {
        let source = conflicts::get(c, &conflict).map_err(|_| invalid())?;
        let kind = source["entity_type"].as_str().ok_or_else(invalid)?;
        let target = source["entity_id"].as_str().ok_or_else(invalid)?;
        let d: conflicts::Decision = serde_json::from_str(&body).map_err(|_| invalid())?;
        if !valid_id(&id)
            || !valid_id(&client)
            || !sync::valid_generation(&generation)
            || id != d.decision_id
            || !d.confirm
            || d.expected_version < 0
            || !matches!(d.action.as_str(), "keep_remote" | "submit" | "recreate")
            || source["generation"] != generation
            || source["request_id"] == id
        {
            return Err(invalid());
        }
        let canonical = if d.action == "keep_remote" {
            if d.command.is_some() {
                return Err(invalid());
            }
            None
        } else {
            if source["base_version"] != 0 && source["base"].is_null() {
                return Err(invalid());
            }
            let command = d.command.as_ref().ok_or_else(invalid)?;
            let command_id = conflicts::entity_id(kind, command).ok_or_else(invalid)?;
            if command["request_id"] != id
                || command["base_version"]
                    != if d.action == "recreate" {
                        0
                    } else {
                        d.expected_version
                    }
                || (d.action == "submit" && command_id != target)
                || (d.action == "recreate" && command_id == target)
            {
                return Err(invalid());
            }
            Some(conflicts::canonical_command(kind, command.clone()).map_err(|_| invalid())?)
        };
        if let Some(status) = status {
            let r: Value = serde_json::from_str(result.as_deref().ok_or_else(invalid)?)
                .map_err(|_| invalid())?;
            if status == 200
                && (r["conflict_id"] != conflict
                    || r["decision_id"] != id
                    || !r["result"].is_object())
            {
                return Err(invalid());
            }
            if status == 409 && !r["error"].is_string() {
                return Err(invalid());
            }
            if r["error"] == "conflict_remote_changed" {
                let version = r["current"]["version"].as_i64().unwrap_or(0);
                if status != 409
                    || r["decision_id"] != id
                    || version == d.expected_version
                    || r["current"]
                        != conflicts::historical(c, kind, target, Some(version))
                            .map_err(|_| invalid())?
                {
                    return Err(invalid());
                }
            } else if let Some(canonical) = &canonical {
                let table = match kind {
                    "record" => "sync_requests",
                    "todo" => "todo_requests",
                    "event" => "event_requests",
                    "series" => "series_requests",
                    _ => "finance_requests",
                };
                let receipt=c.query_row(&format!("SELECT request_json,response_json,response_status FROM {table} WHERE device_id=?1 AND request_id=?2"),(&client,&id),|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,u16>(2)?))).optional().map_err(|_|invalid())?.ok_or_else(invalid)?;
                let expected: Value = serde_json::from_str(&receipt.1).map_err(|_| invalid())?;
                if receipt.0 != *canonical
                    || receipt.2 != status
                    || if status == 200 {
                        r["result"] != expected
                    } else {
                        r != expected
                    }
                {
                    return Err(invalid());
                }
            } else {
                let current = conflicts::historical(c, kind, target, Some(d.expected_version))
                    .map_err(|_| invalid())?;
                if status != 200
                    || r["result"]
                        != serde_json::json!({"kept_remote":true,"current":current,"decision_id":id})
                {
                    return Err(invalid());
                }
            }
        }
    }
    Ok(())
}
