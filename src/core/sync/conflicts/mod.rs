//! Persistent manual reconciliation. Never chooses a winner or merges fields.
use super::{EntityAdapter, find_entity};
use crate::core::{
    http::{ApiError, Reply},
    identity::{Scope, valid_id},
};
use rusqlite::{
    Connection, OptionalExtension, Row, Transaction, params_from_iter, types::Value as SqlValue,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

mod decisions;

pub(crate) use decisions::Decision;
pub(super) use decisions::{Apply, apply, decide};

#[derive(Serialize)]
pub(crate) struct Conflict {
    pub id: String,
    pub client_id: String,
    pub entity_type: String,
    pub entity_id: String,
    pub request_id: String,
    pub generation: String,
    pub base_version: i64,
    pub base: Value,
    pub command: Value,
    pub local: Value,
    pub remote: Value,
    pub reason: String,
    pub resolved: bool,
}

impl Conflict {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            client_id: row.get(1)?,
            entity_type: row.get(2)?,
            entity_id: row.get(3)?,
            request_id: row.get(4)?,
            generation: row.get(5)?,
            base_version: row.get(6)?,
            base: parse(row.get(7)?)?,
            command: parse(row.get(8)?)?,
            local: parse(row.get(9)?)?,
            remote: parse(row.get(10)?)?,
            reason: row.get(11)?,
            resolved: row.get(12)?,
        })
    }

    pub(crate) fn read(connection: &Connection, id: &str) -> Result<Self, ApiError> {
        if !valid_id(id) {
            return Err(ApiError::bad_request("invalid_conflict_id"));
        }
        connection
            .query_row(
                "SELECT id,client_id,entity_type,entity_id,request_id,generation,base_version,
                    base_json,request_json,local_json,remote_json,reason,resolved
             FROM sync_conflicts WHERE id=?1",
                [id],
                Self::from_row,
            )
            .optional()?
            .ok_or_else(|| ApiError::not_found("conflict_not_found"))
    }

    pub(crate) fn base_available(&self) -> bool {
        self.base_version == 0 || !self.base.is_null()
    }

    pub(crate) fn snapshot(
        &self,
        c: &Connection,
        entities: &'static [&'static EntityAdapter],
        version: Option<i64>,
    ) -> Result<Value, ApiError> {
        historical(c, entities, &self.entity_type, &self.entity_id, version)
    }

    pub(crate) fn matches_receipt(
        &self,
        entity: &EntityAdapter,
        command: &Value,
        response: &Value,
        base: &Value,
    ) -> bool {
        self.id == conflict_id(&self.client_id, &self.entity_type, &self.request_id)
            && command[entity.command_id_field].as_str() == Some(self.entity_id.as_str())
            && command["base_version"] == self.base_version
            && command["request_id"] == self.request_id
            && self.command == *command
            && self.remote == response["current"]
            && self.reason == response["error"]
            && self.base == *base
            && self.local == (entity.local_candidate)(base, command)
    }
}

pub(crate) fn base_candidate(id_field: &str, base: &Value, command: &Value) -> Value {
    if base.is_null() {
        json!({"id": command[id_field], "version": command["base_version"], "deleted": false})
    } else {
        base.clone()
    }
}

pub(crate) fn explicit_candidate(base: &Value, operation: &Value) -> Value {
    json!({"candidate_kind": "explicit_command", "base": base, "operation": operation})
}

fn parse(s: String) -> rusqlite::Result<Value> {
    serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery)
}

fn conflict_id(client: &str, kind: &str, request: &str) -> String {
    Sha256::digest(format!("conflict-v1\0{client}\0{kind}\0{request}").as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(crate) fn capture(
    tx: &Transaction<'_>,
    client: &str,
    entity: &EntityAdapter,
    canonical: &str,
    reply: &Reply,
) -> Result<(), ApiError> {
    if reply.status.as_u16() != 409 {
        return Ok(());
    }
    let r: Value = serde_json::from_str(canonical).map_err(|_| ApiError::internal())?;
    let id = r[entity.command_id_field]
        .as_str()
        .ok_or_else(ApiError::internal)?;
    let request = r["request_id"].as_str().ok_or_else(ApiError::internal)?;
    let version = r["base_version"].as_i64().ok_or_else(ApiError::internal)?;
    let base = historical_entity(tx, entity, id, Some(version))?;
    let local = (entity.local_candidate)(&base, &r);
    let key = conflict_id(client, entity.entity_type, request);
    let generation: String = tx.query_row(
        "SELECT generation FROM sync_history WHERE singleton=1",
        [],
        |r| r.get(0),
    )?;
    tx.execute(
        "INSERT INTO sync_conflicts(id,client_id,entity_type,entity_id,request_id,generation,base_version,base_json,request_json,local_json,remote_json,reason) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        rusqlite::params![
            key,
            client,
            entity.entity_type,
            id,
            request,
            generation,
            version,
            base.to_string(),
            canonical,
            local.to_string(),
            reply.body["current"].to_string(),
            reply.body["error"].as_str().unwrap_or("business_conflict")
        ],
    )?;
    Ok(())
}

pub(crate) fn historical(
    c: &Connection,
    entities: &'static [&'static EntityAdapter],
    kind: &str,
    id: &str,
    version: Option<i64>,
) -> Result<Value, ApiError> {
    let entity =
        find_entity(entities, kind).ok_or_else(|| ApiError::bad_request("invalid_entity_type"))?;
    historical_entity(c, entity, id, version)
}

pub(crate) fn historical_entity(
    c: &Connection,
    entity: &EntityAdapter,
    id: &str,
    version: Option<i64>,
) -> Result<Value, ApiError> {
    if version == Some(0) {
        return Ok(Value::Null);
    }
    let schema: i32 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if schema < entity.min_schema {
        return Ok(Value::Null);
    }
    let mut columns = vec!["version".to_owned(), "deleted".to_owned()];
    for &(col_schema, col_name) in entity.sync_columns {
        if schema >= col_schema {
            columns.push(col_name.to_owned());
        } else {
            columns.push(format!("NULL AS {col_name}"));
        }
    }
    let predicate = if version.is_some() {
        " AND version=?2"
    } else {
        ""
    };
    let sql = format!(
        "SELECT {} FROM sync_changes WHERE {}=?1{predicate} ORDER BY version DESC LIMIT 1",
        columns.join(", "),
        entity.sync_id_column
    );
    let mut statement = c.prepare(&sql)?;
    let row = if let Some(version) = version {
        statement.query_row(rusqlite::params![id, version], |row| {
            (entity.decode_sync_row)(row)
        })
    } else {
        statement.query_row([id], |row| (entity.decode_sync_row)(row))
    }
    .optional()?;
    Ok(row.unwrap_or(Value::Null))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(in crate::core::sync) struct List {
    #[serde(default)]
    pub after: String,
    #[serde(default)]
    pub include_resolved: bool,
}

pub(in crate::core::sync) fn list(
    tx: &Transaction<'_>,
    entities: &'static [&'static EntityAdapter],
    scope: Scope,
    q: List,
) -> Result<Reply, ApiError> {
    if !q.after.is_empty() && !valid_id(&q.after) {
        return Err(ApiError::bad_request("invalid_cursor"));
    }
    let mut params = vec![
        SqlValue::Text(q.after),
        SqlValue::Integer(i64::from(q.include_resolved)),
    ];
    let scope_clause = if scope.is_all() {
        String::new()
    } else {
        let mut placeholders = Vec::new();
        for entity in entities.iter().filter(|e| e.scope == scope) {
            placeholders.push(format!("?{}", params.len() + 1));
            params.push(SqlValue::Text(entity.entity_type.to_owned()));
        }
        if placeholders.is_empty() {
            " AND 1=0".to_owned()
        } else {
            format!(" AND entity_type IN ({})", placeholders.join(","))
        }
    };
    let sql = format!(
        "SELECT id,entity_type,entity_id,client_id,request_id,reason,resolved FROM sync_conflicts WHERE id>?1 AND (?2 OR resolved=0){scope_clause} ORDER BY id LIMIT 51"
    );
    let mut stmt = tx.prepare(&sql)?;
    let mut rows: Vec<Value> = stmt
        .query_map(params_from_iter(params), |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "entity_type": r.get::<_, String>(1)?,
                "entity_id": r.get::<_, String>(2)?,
                "client_id": r.get::<_, String>(3)?,
                "request_id": r.get::<_, String>(4)?,
                "reason": r.get::<_, String>(5)?,
                "resolved": r.get::<_, bool>(6)?
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let more = rows.len() > 50;
    rows.truncate(50);
    Ok(Reply::ok(
        json!({"conflict_api_version":1,"next_after":rows.last().map(|r|r["id"].clone()),"has_more":more,"conflicts":rows}),
    ))
}

pub(in crate::core::sync) fn detail(
    tx: &Transaction<'_>,
    entities: &'static [&'static EntityAdapter],
    scope: Scope,
    id: &str,
    dedicated_channel: bool,
) -> Result<Reply, ApiError> {
    let conflict = Conflict::read(tx, id)?;
    let entity = find_entity(entities, &conflict.entity_type).ok_or_else(ApiError::internal)?;
    scope.check(entity.scope)?;
    let mut row = json!(&conflict);
    row["current"] = conflict.snapshot(tx, entities, None)?;
    if !dedicated_channel && let Some(redact) = entity.redact_conflict_detail {
        redact(&conflict, &mut row);
        row["base_available"] = json!(conflict.base_available());
        return Ok(Reply::ok(json!({"conflict_api_version":1,"conflict":row})));
    }
    if let Some(enrich) = entity.enrich_conflict_detail {
        enrich(tx, &conflict, &mut row)?;
    }
    let mut stmt = tx.prepare(
        "SELECT id,client_id,decision_json,result_status,result_json FROM sync_decisions WHERE conflict_id=?1 ORDER BY client_id,id",
    )?;
    row["decisions"] = json!(
        stmt.query_map([id], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "client_id": r.get::<_, String>(1)?,
                "decision": parse(r.get(2)?)?,
                "status": r.get::<_, Option<u16>>(3)?,
                "result": r.get::<_, Option<String>>(4)?.map(parse).transpose()?
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    );
    row["base_available"] = json!(conflict.base_available());
    Ok(Reply::ok(json!({"conflict_api_version":1,"conflict":row})))
}
