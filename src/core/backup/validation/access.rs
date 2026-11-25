//! Authentication state, client sync scopes, and manual conflict receipts.
use super::super::BackupDomain;
use crate::core::{
    identity::{Scope, valid_id},
    storage::no_violations,
    sync::{
        self, EntityAdapter,
        conflicts::{Conflict, Decision},
    },
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

fn invalid() -> String {
    "invalid owner/session/conflict state".into()
}

pub(super) fn validate(
    c: &Connection,
    version: i32,
    entities: &'static [&'static EntityAdapter],
) -> Result<(), String> {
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
    no_violations(c, "SELECT abs(count(*)-1) FROM owner_login_limit")?;
    no_violations(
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
        validate_candidate(c, entities, &Conflict::read(c, &id).map_err(|_| invalid())?)?;
    }
    validate_decisions(c, entities)
}

fn receipt(
    c: &Connection,
    entity: &EntityAdapter,
    client: &str,
    request: &str,
) -> Result<(String, Value, u16), String> {
    let (body, response, status): (String, String, u16) = c
        .query_row(
            &format!(
                "SELECT request_json,response_json,response_status FROM {} WHERE device_id=?1 AND request_id=?2",
                entity.request_table
            ),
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

fn validate_candidate(
    c: &Connection,
    entities: &'static [&'static EntityAdapter],
    conflict: &Conflict,
) -> Result<(), String> {
    if !valid_id(&conflict.client_id)
        || !valid_id(&conflict.request_id)
        || !valid_id(&conflict.entity_id)
        || !sync::valid_generation(&conflict.generation)
    {
        return Err(invalid());
    }
    let entity = sync::find_entity(entities, &conflict.entity_type).ok_or_else(invalid)?;
    let (body, response, status) = receipt(c, entity, &conflict.client_id, &conflict.request_id)?;
    let command = serde_json::from_str(&body).map_err(|_| invalid())?;
    let base = conflict
        .snapshot(c, entities, Some(conflict.base_version))
        .map_err(|_| invalid())?;
    if status != 409 || !conflict.matches_receipt(entity, &command, &response, &base) {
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

fn validate_decisions(
    c: &Connection,
    entities: &'static [&'static EntityAdapter],
) -> Result<(), String> {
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
        let entity = sync::find_entity(entities, &source.entity_type).ok_or_else(invalid)?;
        let decision: Decision = serde_json::from_str(&body).map_err(|_| invalid())?;
        decision.validate_form().map_err(|_| invalid())?;
        if id != decision.decision_id || !valid_id(&client) || source.generation != generation {
            return Err(invalid());
        }
        let canonical = decision
            .validated_command(entity, &source)
            .map_err(|_| invalid())?;
        if let Some(status) = status {
            let result = serde_json::from_str(result.as_deref().ok_or_else(invalid)?)
                .map_err(|_| invalid())?;
            validate_result(
                c,
                entities,
                entity,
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

#[allow(clippy::too_many_arguments)]
fn validate_result(
    c: &Connection,
    entities: &'static [&'static EntityAdapter],
    entity: &EntityAdapter,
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
        let current = source
            .snapshot(c, entities, Some(version))
            .map_err(|_| invalid())?;
        decision
            .validate_current(entity, source, &current)
            .map_err(|_| invalid())?;
        let expected =
            json!({"error":"conflict_remote_changed","current":current,"decision_id":id});
        if status != 409 || version == decision.expected_version || *result != expected {
            return Err(invalid());
        }
        return Ok(());
    }
    if entity
        .check_backup_decision_current
        .is_some_and(|required| required(source))
    {
        let current = source
            .snapshot(c, entities, Some(decision.expected_version))
            .map_err(|_| invalid())?;
        decision
            .validate_current(entity, source, &current)
            .map_err(|_| invalid())?;
    }
    let body = if let Some(canonical) = canonical {
        let (request, response, receipt_status) = receipt(c, entity, client, id)?;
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
            .snapshot(c, entities, Some(decision.expected_version))
            .map_err(|_| invalid())?;
        json!({"kept_remote":true,"current":current,"decision_id":id})
    };
    if status != 200 || *result != json!({"conflict_id":source.id,"decision_id":id,"result":body}) {
        return Err(invalid());
    }
    Ok(())
}

// Schema 22 client progress and module ownership of retained activity.
pub(crate) fn validate_clients(
    connection: &Connection,
    entities: &'static [&'static EntityAdapter],
    domains: &'static [&'static BackupDomain],
) -> Result<(), String> {
    let valid_scopes = Scope::ALL
        .iter()
        .map(|s| format!("'{}'", s.as_str()))
        .collect::<Vec<_>>()
        .join(",");
    // For scoped clients -1 means no unacknowledged page, including after ACK.
    // A nonnegative value freezes even an empty page whose next cursor equals ACK.
    no_violations(
        connection,
        &format!(
            "SELECT count(*) FROM devices WHERE sync_scope NOT IN ({valid_scopes})
         OR baseline_target<0 OR baseline_target>(SELECT coalesce(max(sequence),0) FROM sync_changes)
         OR (sync_scope='all' AND baseline_target!=0)
         OR (sync_scope!='all' AND (
             (baseline_seen_cursor>=0 AND acknowledged_cursor>baseline_seen_cursor)
             OR (baseline_required=1 AND (acknowledged_cursor>baseline_target OR baseline_seen_cursor>baseline_target))
             OR (baseline_required=0 AND acknowledged_cursor<baseline_target)))"
        ),
    )?;
    let version: i32 = connection
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(|_| "cannot read client schema version")?;
    let mut activity_sources = vec!["SELECT device_id,entity_type FROM sync_changes".to_owned()];
    for entity in entities {
        activity_sources.push(format!(
            "SELECT device_id,'{}' FROM {}",
            entity.entity_type, entity.request_table
        ));
    }
    activity_sources.push("SELECT client_id,entity_type FROM sync_conflicts".to_owned());
    activity_sources.push(
        "SELECT d.client_id,c.entity_type FROM sync_decisions d JOIN sync_conflicts c ON c.id=d.conflict_id".to_owned(),
    );
    for domain in domains {
        for extra in (domain.extra_client_activity)(version) {
            activity_sources.push((*extra).to_owned());
        }
    }
    let activity = activity_sources.join("\n            UNION ALL ");
    let mut scope_rules = vec!["d.sync_scope='all'".to_owned()];
    for scope in Scope::ALL.iter().copied().filter(|s| !s.is_all()) {
        let allowed: Vec<_> = entities
            .iter()
            .filter(|e| e.scope == scope)
            .map(|e| format!("'{}'", e.entity_type))
            .collect();
        if !allowed.is_empty() {
            scope_rules.push(format!(
                "(d.sync_scope='{}' AND a.entity_type IN ({}))",
                scope.as_str(),
                allowed.join(",")
            ));
        }
    }
    let allowed_expr = scope_rules.join("\n             OR ");
    // Enum validity cannot prove a client's original scope. Retained activity can
    // still disprove a scope that would never have been allowed to create it.
    no_violations(
        connection,
        &format!(
            "WITH activity(client_id,entity_type) AS (
            {activity}
         ) SELECT count(*) FROM activity a LEFT JOIN devices d ON d.id=a.client_id
         WHERE d.id IS NULL OR NOT ({allowed_expr})"
        ),
    )?;
    Ok(())
}
