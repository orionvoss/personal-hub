//! Persistent manual reconciliation. Never chooses a winner or merges fields.
use crate::core::{
    http::{ApiError, Reply},
    identity::{Device, valid_id},
};
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(crate) fn historical(
    c: &Connection,
    kind: &str,
    id: &str,
    version: Option<i64>,
) -> Result<Value, ApiError> {
    let column = match kind {
        "record" => "record_id",
        "todo" => "todo_id",
        "event" => "event_id",
        "series" => "series_id",
        "finance" => "finance_id",
        _ => return Err(ApiError::bad_request("invalid_entity_type")),
    };
    if version == Some(0) {
        return Ok(Value::Null);
    }
    let predicate = if version.is_some() {
        " AND version=?2"
    } else {
        ""
    };
    let sql = format!(
        "SELECT sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed,event_id,event_data,series_id,series_data,deadline,plan,finance_id,finance_data FROM sync_changes WHERE {column}=?1{predicate} ORDER BY version DESC LIMIT 1"
    );
    let mut statement = c.prepare(&sql)?;
    let row = if let Some(version) = version {
        statement.query_row(rusqlite::params![id, version], super::snapshots::from_row)
    } else {
        statement.query_row([id], super::snapshots::from_row)
    }
    .optional()?;
    Ok(row.map(|r| r[kind].clone()).unwrap_or(Value::Null))
}
pub(crate) fn entity_id<'a>(kind: &str, r: &'a Value) -> Option<&'a str> {
    r[match kind {
        "record" => "record_id",
        "todo" => "todo_id",
        "event" => "event_id",
        "series" => "series_id",
        _ => "id",
    }]
    .as_str()
}
pub(crate) fn canonical_command(kind: &str, command: Value) -> Result<String, ApiError> {
    match kind {
        "record" => serde_json::to_string(
            &serde_json::from_value::<super::model::Push>(command)
                .map_err(|_| ApiError::bad_request("invalid_decision_command"))?,
        )
        .map_err(|_| ApiError::internal()),
        "todo" => crate::modules::time::todos::sync_canonical(command),
        "event" => crate::modules::time::events::sync_canonical(command),
        "series" => crate::modules::time::recurrence::sync_canonical(command),
        "finance" => crate::modules::finance::sync_canonical(command),
        _ => Err(ApiError::bad_request("invalid_entity_type")),
    }
}
pub(crate) fn local_candidate(kind: &str, base: &Value, r: &Value) -> Value {
    let mut local = base.clone();
    if local.is_null() {
        local = json!({"id":entity_id(kind,r),"version":r["base_version"],"deleted":false});
    }
    let op = &r["operation"];
    match op["type"].as_str().unwrap_or("") {
        "put" if kind == "record" => local["content"] = op["content"].clone(),
        "put" | "replace" if matches!(kind, "event" | "finance") => {
            local["data"] = op["data"].clone()
        }
        "create" if kind == "event" => local["data"] = op["data"].clone(),
        "create" | "replace" if kind == "series" => {
            if local["data"].is_null() {
                local["data"] = json!({"exceptions":[]});
            }
            local["data"]["event"] = op["event"].clone();
            local["data"]["rule"] = op["rule"].clone();
        }
        "delete" => {
            local["deleted"] = json!(true);
            if kind == "record" {
                local["content"] = Value::Null;
            } else if kind == "todo" {
                local["title"] = Value::Null;
                local["completed"] = Value::Null;
                local.as_object_mut().unwrap().remove("deadline");
                local.as_object_mut().unwrap().remove("plan");
            } else {
                local["data"] = Value::Null;
            }
        }
        _ if kind == "todo" => {
            for name in ["title", "completed", "deadline", "plan"] {
                if let Some(value) = op.get(name) {
                    if value.is_null() && matches!(name, "deadline" | "plan") {
                        local.as_object_mut().unwrap().remove(name);
                    } else {
                        local[name] = value.clone();
                    }
                }
            }
            if local.get("completed").is_none() {
                local["completed"] = json!(false);
            }
        }
        _ => return json!({"candidate_kind":"explicit_command","base":base,"operation":op}),
    }
    local
}
pub(crate) fn capture(
    tx: &Transaction<'_>,
    client: &str,
    kind: &str,
    canonical: &str,
    reply: &Reply,
) -> Result<(), ApiError> {
    if reply.status.as_u16() != 409 {
        return Ok(());
    }
    let r: Value = serde_json::from_str(canonical).map_err(|_| ApiError::internal())?;
    let id = entity_id(kind, &r).ok_or_else(ApiError::internal)?;
    let request = r["request_id"].as_str().ok_or_else(ApiError::internal)?;
    let version = r["base_version"].as_i64().ok_or_else(ApiError::internal)?;
    let base = historical(tx, kind, id, Some(version))?;
    let local = local_candidate(kind, &base, &r);
    let key = Sha256::digest(format!("conflict-v1\0{client}\0{kind}\0{request}").as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let generation: String = tx.query_row(
        "SELECT generation FROM sync_history WHERE singleton=1",
        [],
        |r| r.get(0),
    )?;
    tx.execute("INSERT INTO sync_conflicts(id,client_id,entity_type,entity_id,request_id,generation,base_version,base_json,request_json,local_json,remote_json,reason) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",rusqlite::params![key,client,kind,id,request,generation,version,base.to_string(),canonical,local.to_string(),reply.body["current"].to_string(),reply.body["error"].as_str().unwrap_or("business_conflict")])?;
    Ok(())
}
pub(crate) fn get(c: &Connection, id: &str) -> Result<Value, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_conflict_id"));
    }
    let row=c.query_row("SELECT id,client_id,entity_type,entity_id,request_id,generation,base_version,base_json,request_json,local_json,remote_json,reason,resolved FROM sync_conflicts WHERE id=?1",[id],|r|{
        Ok(json!({"id":r.get::<_,String>(0)?,"client_id":r.get::<_,String>(1)?,"entity_type":r.get::<_,String>(2)?,"entity_id":r.get::<_,String>(3)?,"request_id":r.get::<_,String>(4)?,"generation":r.get::<_,String>(5)?,"base_version":r.get::<_,i64>(6)?,"base":parse(r.get(7)?)?,"command":parse(r.get(8)?)?,"local":parse(r.get(9)?)?,"remote":parse(r.get(10)?)?,"reason":r.get::<_,String>(11)?,"resolved":r.get::<_,bool>(12)?}))
    }).optional()?.ok_or_else(||ApiError::not_found("conflict_not_found"))?;
    Ok(row)
}
fn parse(s: String) -> rusqlite::Result<Value> {
    serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery)
}
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct List {
    #[serde(default)]
    pub after: String,
    #[serde(default)]
    pub include_resolved: bool,
}
pub(super) fn list(tx: &Transaction<'_>, q: List) -> Result<Reply, ApiError> {
    if !q.after.is_empty() && !valid_id(&q.after) {
        return Err(ApiError::bad_request("invalid_cursor"));
    }
    let mut stmt=tx.prepare("SELECT id,entity_type,entity_id,client_id,request_id,reason,resolved FROM sync_conflicts WHERE id>?1 AND (?2 OR resolved=0) ORDER BY id LIMIT 51")?;
    let mut rows:Vec<Value>=stmt.query_map(rusqlite::params![q.after,q.include_resolved],|r|Ok(json!({"id":r.get::<_,String>(0)?,"entity_type":r.get::<_,String>(1)?,"entity_id":r.get::<_,String>(2)?,"client_id":r.get::<_,String>(3)?,"request_id":r.get::<_,String>(4)?,"reason":r.get::<_,String>(5)?,"resolved":r.get::<_,bool>(6)?})))?.collect::<rusqlite::Result<_>>()?;
    let more = rows.len() > 50;
    rows.truncate(50);
    Ok(Reply::ok(
        json!({"conflict_api_version":1,"next_after":rows.last().map(|r|r["id"].clone()),"has_more":more,"conflicts":rows}),
    ))
}
pub(super) fn detail(tx: &Transaction<'_>, id: &str) -> Result<Reply, ApiError> {
    let mut row = get(tx, id)?;
    row["current"] = historical(
        tx,
        row["entity_type"].as_str().unwrap(),
        row["entity_id"].as_str().unwrap(),
        None,
    )?;
    let mut stmt=tx.prepare("SELECT id,client_id,decision_json,result_status,result_json FROM sync_decisions WHERE conflict_id=?1 ORDER BY client_id,id")?;
    row["decisions"]=json!(stmt.query_map([id],|r|Ok(json!({"id":r.get::<_,String>(0)?,"client_id":r.get::<_,String>(1)?,"decision":parse(r.get(2)?)?,"status":r.get::<_,Option<u16>>(3)?,"result":r.get::<_,Option<String>>(4)?.map(parse).transpose()?})))?.collect::<rusqlite::Result<Vec<_>>>()?);
    row["base_available"] = json!(row["base_version"] == 0 || !row["base"].is_null());
    Ok(Reply::ok(json!({"conflict_api_version":1,"conflict":row})))
}
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Decision {
    pub decision_id: String,
    pub expected_version: i64,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Value>,
    pub confirm: bool,
}
pub(super) fn decide(
    tx: &Transaction<'_>,
    device: &Device,
    id: &str,
    d: Decision,
) -> Result<Reply, ApiError> {
    if !valid_id(&d.decision_id)
        || d.expected_version < 0
        || !d.confirm
        || !matches!(d.action.as_str(), "keep_remote" | "submit" | "recreate")
    {
        return Err(ApiError::bad_request("invalid_conflict_decision"));
    }
    let conflict = get(tx, id)?;
    if conflict["generation"] != device.sync_generation {
        return Err(ApiError::conflict("conflict_generation_mismatch"));
    }
    if d.decision_id == conflict["request_id"] {
        return Err(ApiError::bad_request("new_decision_request_id_required"));
    }
    let kind = conflict["entity_type"].as_str().unwrap();
    if d.action == "keep_remote" {
        if d.command.is_some() {
            return Err(ApiError::bad_request("unexpected_command"));
        }
    } else {
        if conflict["base_version"] != 0 && conflict["base"].is_null() {
            return Err(ApiError::conflict("common_base_unavailable"));
        }
        let command = d
            .command
            .as_ref()
            .ok_or_else(|| ApiError::bad_request("decision_command_required"))?;
        let target = entity_id(kind, command)
            .ok_or_else(|| ApiError::bad_request("invalid_decision_command"))?;
        canonical_command(kind, command.clone())?;
        if command["request_id"] != d.decision_id
            || command["base_version"]
                != if d.action == "recreate" {
                    0
                } else {
                    d.expected_version
                }
        {
            return Err(ApiError::bad_request("decision_identity_mismatch"));
        }
        if d.action == "recreate" {
            if target == conflict["entity_id"] {
                return Err(ApiError::bad_request("new_entity_id_required"));
            }
        } else if target != conflict["entity_id"] {
            return Err(ApiError::bad_request("decision_entity_mismatch"));
        }
    }
    let canonical = serde_json::to_string(&d).map_err(|_| ApiError::internal())?;
    let prior: Option<(String, String)> = tx
        .query_row(
            "SELECT conflict_id,decision_json FROM sync_decisions WHERE client_id=?1 AND id=?2",
            (&device.device_id, &d.decision_id),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((prior_id, body)) = prior {
        if prior_id != id || body != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
    } else {
        if conflict["resolved"] == true {
            return Err(ApiError::conflict("conflict_already_resolved"));
        }
        tx.execute("INSERT INTO sync_decisions(id,conflict_id,client_id,generation,decision_json) VALUES(?1,?2,?3,?4,?5)",(&d.decision_id,id,&device.device_id,&device.sync_generation,canonical))?;
    }
    Ok(Reply::ok(
        json!({"saved":true,"decision_id":d.decision_id,"conflict_id":id}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Apply {
    pub decision_id: String,
}
pub(super) fn apply(
    tx: &Transaction<'_>,
    device: Device,
    id: &str,
    a: Apply,
) -> Result<Reply, ApiError> {
    let conflict = get(tx, id)?;
    let (generation,body,status,result):(String,String,Option<u16>,Option<String>)=tx.query_row("SELECT generation,decision_json,result_status,result_json FROM sync_decisions WHERE client_id=?1 AND id=?2 AND conflict_id=?3",(&device.device_id,&a.decision_id,id),|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?.ok_or_else(||ApiError::not_found("decision_not_found"))?;
    if generation != device.sync_generation || conflict["generation"] != device.sync_generation {
        return Err(ApiError::conflict("conflict_generation_mismatch"));
    }
    if let Some(status) = status {
        return Reply::from_cached(status, result.as_deref().ok_or_else(ApiError::internal)?);
    }
    if conflict["resolved"] == true {
        return Err(ApiError::conflict("conflict_already_resolved"));
    }
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    let d: Decision = serde_json::from_str(&body).map_err(|_| ApiError::internal())?;
    let kind = conflict["entity_type"].as_str().unwrap();
    let current = historical(tx, kind, conflict["entity_id"].as_str().unwrap(), None)?;
    let reply = if current["version"].as_i64().unwrap_or(0) != d.expected_version {
        Reply::conflict(
            json!({"error":"conflict_remote_changed","current":current,"decision_id":d.decision_id}),
        )
    } else if d.action == "keep_remote" {
        Reply::ok(json!({"kept_remote":true,"current":current,"decision_id":d.decision_id}))
    } else {
        if current["deleted"] == true && d.action != "recreate" {
            return Err(ApiError::conflict("deleted_entity_requires_new_id"));
        }
        if d.action == "recreate" && current["deleted"] != true {
            return Err(ApiError::bad_request("recreate_requires_tombstone"));
        }
        let command = d
            .command
            .ok_or_else(|| ApiError::bad_request("decision_command_required"))?;
        match kind {
            "record" => super::records::push(
                tx,
                device.clone(),
                serde_json::from_value(command)
                    .map_err(|_| ApiError::bad_request("invalid_decision_command"))?,
            )?,
            "todo" => crate::modules::time::todos::sync_command(tx, device.clone(), command)?,
            "event" => crate::modules::time::events::sync_command(tx, device.clone(), command)?,
            "series" => {
                crate::modules::time::recurrence::sync_command(tx, device.clone(), command)?
            }
            "finance" => crate::modules::finance::sync_command(tx, device.clone(), command)?,
            _ => return Err(ApiError::internal()),
        }
    };
    let reply = if reply.status.is_success() {
        Reply::ok(json!({"conflict_id":id,"decision_id":a.decision_id,"result":reply.body}))
    } else {
        reply
    };
    tx.execute(
        "UPDATE sync_decisions SET result_status=?1,result_json=?2 WHERE client_id=?3 AND id=?4",
        (
            reply.status.as_u16(),
            reply.body.to_string(),
            &device.device_id,
            &a.decision_id,
        ),
    )?;
    if reply.status.is_success() {
        tx.execute("UPDATE sync_conflicts SET resolved=1 WHERE id=?1", [id])?;
    }
    Ok(reply)
}
