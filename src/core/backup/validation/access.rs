//! Authentication state and manual candidates are checked against original receipts.
use crate::core::{
    identity::valid_id,
    sync::{
        self,
        conflicts::{Conflict, Decision},
    },
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

fn invalid() -> String {
    "invalid owner/session/conflict state".into()
}

pub(super) fn validate(c: &Connection, version: i32) -> Result<(), String> {
    let invalid_owner = if version == 13 {
        // Schema 13 artifacts still require their original username and session checks.
        let username: Option<String> = c
            .query_row(
                "SELECT username FROM owner_account WHERE singleton=1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| invalid())?;
        if username.is_some_and(|name| {
            name.is_empty()
                || name.len() > 64
                || name.trim() != name
                || name.chars().any(char::is_control)
        }) {
            return Err(invalid());
        }
        "NOT EXISTS(SELECT 1 FROM owner_account) OR epoch>(SELECT epoch FROM owner_account WHERE singleton=1)"
    } else {
        "NOT EXISTS(SELECT 1 FROM owner_access)
         OR epoch>(SELECT epoch FROM owner_access WHERE singleton=1)
         OR (revoked=0 AND NOT EXISTS(
             SELECT 1 FROM owner_access AS owner WHERE owner.verifier IS NOT NULL AND owner.epoch=owner_sessions.epoch))"
    };
    super::database::no_violations(c, "SELECT abs(count(*)-1) FROM owner_login_limit")?;
    super::database::no_violations(
        c,
        &format!(
            "SELECT count(*) FROM owner_sessions WHERE {invalid_owner} OR last_seen<created_at OR expires_at<=created_at"
        ),
    )?;
    let ids = c
        .prepare("SELECT id FROM sync_conflicts ORDER BY id")
        .map_err(|_| invalid())?
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|_| invalid())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| invalid())?;
    for id in ids {
        validate_candidate(c, &Conflict::read(c, &id).map_err(|_| invalid())?)?;
    }
    validate_decisions(c)
}

fn receipt(
    c: &Connection,
    kind: &str,
    client: &str,
    request: &str,
) -> Result<(String, Value, u16), String> {
    let table = match kind {
        "record" => "sync_requests",
        "todo" => "todo_requests",
        "event" => "event_requests",
        "series" => "series_requests",
        "finance" => "finance_requests",
        "project" => "project_requests",
        "todo_series" => "todo_series_requests",
        "vault" => "vault_requests",
        "mail" => "mail_requests",
        "material" => "material_requests",
        _ => return Err(invalid()),
    };
    let (body, response, status): (String, String, u16) = c
        .query_row(
            &format!("SELECT request_json,response_json,response_status FROM {table} WHERE device_id=?1 AND request_id=?2"),
            (client, request),
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| invalid())?;
    Ok((
        body,
        serde_json::from_str(&response).map_err(|_| invalid())?,
        status,
    ))
}

fn validate_candidate(c: &Connection, conflict: &Conflict) -> Result<(), String> {
    if !valid_id(&conflict.client_id)
        || !valid_id(&conflict.request_id)
        || !valid_id(&conflict.entity_id)
        || !sync::valid_generation(&conflict.generation)
    {
        return Err(invalid());
    }
    let (body, response, status) = receipt(
        c,
        &conflict.entity_type,
        &conflict.client_id,
        &conflict.request_id,
    )?;
    let command = serde_json::from_str(&body).map_err(|_| invalid())?;
    let base = conflict
        .snapshot(c, Some(conflict.base_version))
        .map_err(|_| invalid())?;
    if status != 409 || !conflict.matches_receipt(&command, &response, &base) {
        return Err(invalid());
    }
    let successes: i64 = c
        .query_row(
            "SELECT count(*) FROM sync_decisions WHERE conflict_id=?1 AND result_status=200",
            [&conflict.id],
            |r| r.get(0),
        )
        .map_err(|_| invalid())?;
    if successes != i64::from(conflict.resolved) {
        return Err(invalid());
    }
    Ok(())
}

fn validate_decisions(c: &Connection) -> Result<(), String> {
    let mut statement = c
        .prepare(
            "SELECT id,client_id,conflict_id,generation,decision_json,result_status,result_json
         FROM sync_decisions",
        )
        .map_err(|_| invalid())?;
    let decisions = statement
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<u16>>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        })
        .map_err(|_| invalid())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| invalid())?;
    for (id, client, conflict, generation, body, status, result) in decisions {
        let source = Conflict::read(c, &conflict).map_err(|_| invalid())?;
        let decision: Decision = serde_json::from_str(&body).map_err(|_| invalid())?;
        decision.validate_form().map_err(|_| invalid())?;
        if id != decision.decision_id || !valid_id(&client) || source.generation != generation {
            return Err(invalid());
        }
        let canonical = decision.validated_command(&source).map_err(|_| invalid())?;
        if let Some(status) = status {
            let result = serde_json::from_str(result.as_deref().ok_or_else(invalid)?)
                .map_err(|_| invalid())?;
            validate_result(
                c,
                &source,
                &decision,
                &client,
                canonical.as_deref(),
                status,
                &result,
            )?;
        }
    }
    Ok(())
}

fn validate_result(
    c: &Connection,
    source: &Conflict,
    decision: &Decision,
    client: &str,
    canonical: Option<&str>,
    status: u16,
    result: &Value,
) -> Result<(), String> {
    let id = &decision.decision_id;
    if result["error"] == "conflict_remote_changed" {
        let version = result["current"]["version"].as_i64().unwrap_or(0);
        let current = source.snapshot(c, Some(version)).map_err(|_| invalid())?;
        decision
            .validate_current(source, &current)
            .map_err(|_| invalid())?;
        let expected =
            json!({"error":"conflict_remote_changed","current":current,"decision_id":id});
        if status != 409 || version == decision.expected_version || *result != expected {
            return Err(invalid());
        }
        return Ok(());
    }
    if source.entity_type == "vault" && source.entity_id == "vault-header" {
        let current = source
            .snapshot(c, Some(decision.expected_version))
            .map_err(|_| invalid())?;
        decision
            .validate_current(source, &current)
            .map_err(|_| invalid())?;
    }
    let body = if let Some(canonical) = canonical {
        let (request, response, receipt_status) = receipt(c, &source.entity_type, client, id)?;
        if request != canonical || receipt_status != status {
            return Err(invalid());
        }
        if status == 409 {
            return if *result == response {
                Ok(())
            } else {
                Err(invalid())
            };
        }
        response
    } else {
        let current = source
            .snapshot(c, Some(decision.expected_version))
            .map_err(|_| invalid())?;
        json!({"kept_remote":true,"current":current,"decision_id":id})
    };
    if status != 200 || *result != json!({"conflict_id":source.id,"decision_id":id,"result":body}) {
        return Err(invalid());
    }
    Ok(())
}
