//! Persistent manual reconciliation. Never chooses a winner or merges fields.
use crate::core::{
    http::{ApiError, Reply},
    identity::{Device, valid_id},
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction};
use serde::{Deserialize, Serialize};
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
        "todo_series" => "todo_series_id",
        "vault" => "vault_id",
        "mail" => "mail_id",
        "material" => "material_id",
        "project" => "project_id",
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
    let schema: i32 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let extra = if schema >= 15 {
        "project_id,project_data,relations"
    } else {
        "NULL,NULL,NULL"
    };
    let execution = if schema >= 16 {
        "todo_extra_plans,todo_completed_at"
    } else {
        "NULL,NULL"
    };
    let recurring = if schema >= 17 {
        "todo_source,todo_skipped,todo_series_id,todo_series_data"
    } else {
        "NULL,NULL,NULL,NULL"
    };
    let material_columns = if schema >= 20 {
        "material_id,material_data"
    } else {
        "NULL,NULL"
    };
    let mail_columns = if schema >= 19 {
        "mail_id,mail_data"
    } else {
        "NULL,NULL"
    };
    let vault_columns = if schema >= 18 {
        "vault_id,vault_data"
    } else {
        "NULL,NULL"
    };
    let sql = format!(
        "SELECT sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed,event_id,event_data,series_id,series_data,deadline,plan,finance_id,finance_data,{extra},{execution},{recurring},{vault_columns},{mail_columns},{material_columns} FROM sync_changes WHERE {column}=?1{predicate} ORDER BY version DESC LIMIT 1"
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
fn entity_id<'a>(kind: &str, r: &'a Value) -> Option<&'a str> {
    r[match kind {
        "record" => "record_id",
        "todo" => "todo_id",
        "event" => "event_id",
        "series" => "series_id",
        "todo_series" => "todo_series_id",
        "project" => "project_id",
        "vault" => "vault_object_id",
        "mail" => "mail_object_id",
        "material" => "material_id",
        _ => "id",
    }]
    .as_str()
}
fn canonical_command(kind: &str, command: Value) -> Result<String, ApiError> {
    match kind {
        "record" => serde_json::to_string(
            &serde_json::from_value::<super::model::Push>(command)
                .map_err(|_| ApiError::bad_request("invalid_decision_command"))?,
        )
        .map_err(|_| ApiError::internal()),
        "todo" => crate::modules::time::todos::sync_canonical(command),
        "event" => crate::modules::time::events::sync_canonical(command),
        "series" => crate::modules::time::recurrence::sync_canonical(command),
        "todo_series" => crate::modules::time::todo_series::sync_canonical(command),
        "finance" => crate::modules::finance::sync_canonical(command),
        "vault" => crate::modules::vault::sync_canonical(command),
        "mail" => crate::modules::mail::sync_canonical(command),
        "material" => crate::modules::material::sync_canonical(command),
        "project" => crate::modules::time::projects::sync_canonical(command),
        _ => Err(ApiError::bad_request("invalid_entity_type")),
    }
}
fn local_candidate(kind: &str, base: &Value, r: &Value) -> Value {
    let mut local = base.clone();
    if local.is_null() {
        local = json!({"id":entity_id(kind,r),"version":r["base_version"],"deleted":false});
    }
    let op = &r["operation"];
    if kind == "material" {
        if op["type"] == "create" {
            local["kind"] = op["kind"].clone();
        }
        local["data"] = op.get("data").cloned().unwrap_or(Value::Null);
        local["deleted"] = json!(op["type"] == "delete");
        return local;
    }
    if kind == "mail" {
        match op["type"].as_str().unwrap_or("") {
            "create_draft" | "replace_draft" => {
                local["kind"] = json!("draft");
                local["data"] = op["data"].clone();
            }
            "delete_draft" => {
                local["deleted"] = json!(true);
                local["data"] = Value::Null;
            }
            "annotate" => local["data"]["local"] = op["local"].clone(),
            "update_account" => {
                local["data"]["label"] = op["label"].clone();
                local["data"]["enabled"] = op["enabled"].clone();
            }
            _ => return json!({"candidate_kind":"explicit_command","base":base,"operation":op}),
        }
        return local;
    }
    if kind == "vault" {
        local["kind"] = json!(if entity_id(kind, r) == Some("vault-header") {
            "header"
        } else {
            "item"
        });
        local["data"] = op.get("data").cloned().unwrap_or(Value::Null);
        local["deleted"] = json!(op["type"] == "delete");
        return local;
    }
    match op["type"].as_str().unwrap_or("") {
        "put" if kind == "record" => local["content"] = op["content"].clone(),
        "put" | "replace" if matches!(kind, "event" | "finance") => {
            local["data"] = op["data"].clone()
        }
        "create" if kind == "event" => local["data"] = op["data"].clone(),
        "create" | "replace" if matches!(kind, "project" | "todo_series") => {
            local["data"] = op["data"].clone()
        }
        "end" if kind == "todo_series" => local["data"]["ended_on"] = op["date"].clone(),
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
                local.as_object_mut().unwrap().remove("relations");
                local.as_object_mut().unwrap().remove("extra_plans");
                local.as_object_mut().unwrap().remove("completed_at");
                local.as_object_mut().unwrap().remove("skipped");
            } else {
                local["data"] = Value::Null;
            }
        }
        _ if kind == "todo" => {
            for name in [
                "title",
                "completed",
                "deadline",
                "plan",
                "relations",
                "extra_plans",
                "completed_at",
                "skipped",
            ] {
                if let Some(value) = op.get(name) {
                    if (value.is_null()
                        && matches!(name, "deadline" | "plan" | "relations" | "completed_at"))
                        || (name == "extra_plans" && value.as_array().is_some_and(Vec::is_empty))
                        || (name == "skipped" && value.as_bool() == Some(false))
                    {
                        local.as_object_mut().unwrap().remove(name);
                    } else {
                        local[name] = value.clone();
                    }
                }
            }
            if local.get("completed").is_none() {
                local["completed"] = json!(false);
            }
            if local["completed"] == false {
                local.as_object_mut().unwrap().remove("completed_at");
            }
            if op.get("plan").is_some_and(Value::is_null) {
                local.as_object_mut().unwrap().remove("extra_plans");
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
    let key = conflict_id(client, kind, request);
    let generation: String = tx.query_row(
        "SELECT generation FROM sync_history WHERE singleton=1",
        [],
        |r| r.get(0),
    )?;
    tx.execute("INSERT INTO sync_conflicts(id,client_id,entity_type,entity_id,request_id,generation,base_version,base_json,request_json,local_json,remote_json,reason) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",rusqlite::params![key,client,kind,id,request,generation,version,base.to_string(),canonical,local.to_string(),reply.body["current"].to_string(),reply.body["error"].as_str().unwrap_or("business_conflict")])?;
    Ok(())
}
fn conflict_id(client: &str, kind: &str, request: &str) -> String {
    Sha256::digest(format!("conflict-v1\0{client}\0{kind}\0{request}").as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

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

    fn base_available(&self) -> bool {
        self.base_version == 0 || !self.base.is_null()
    }

    pub(crate) fn snapshot(&self, c: &Connection, version: Option<i64>) -> Result<Value, ApiError> {
        historical(c, &self.entity_type, &self.entity_id, version)
    }

    pub(crate) fn matches_receipt(&self, command: &Value, response: &Value, base: &Value) -> bool {
        self.id == conflict_id(&self.client_id, &self.entity_type, &self.request_id)
            && entity_id(&self.entity_type, command) == Some(self.entity_id.as_str())
            && command["base_version"] == self.base_version
            && command["request_id"] == self.request_id
            && self.command == *command
            && self.remote == response["current"]
            && self.reason == response["error"]
            && self.base == *base
            && self.local == local_candidate(&self.entity_type, base, command)
    }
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
pub(super) fn detail(tx: &Transaction<'_>, id: &str, vault_page: bool) -> Result<Reply, ApiError> {
    let conflict = Conflict::read(tx, id)?;
    if vault_page && conflict.entity_type != "vault" {
        return Err(ApiError::bad_request("vault_conflict_required"));
    }
    let mut row = json!(&conflict);
    row["current"] = conflict.snapshot(tx, None)?;
    if conflict.entity_type == "vault" && !vault_page {
        // The ordinary UI and MCP receive identity/version metadata only.
        for field in ["base", "local", "remote", "current"] {
            let snapshot = &row[field];
            row[field] = if snapshot.is_null() {
                Value::Null
            } else {
                json!({"id":snapshot["id"],"kind":snapshot["kind"],"version":snapshot["version"],"deleted":snapshot["deleted"]})
            };
        }
        row["command"] = json!({});
        row["decisions"] = json!([]);
        row["base_available"] = json!(conflict.base_available());
        row["browser_required"] = json!(true);
        return Ok(Reply::ok(json!({"conflict_api_version":1,"conflict":row})));
    }
    occurrence_candidates(tx, &conflict, &mut row)?;
    let mut stmt=tx.prepare("SELECT id,client_id,decision_json,result_status,result_json FROM sync_decisions WHERE conflict_id=?1 ORDER BY client_id,id")?;
    row["decisions"]=json!(stmt.query_map([id],|r|Ok(json!({"id":r.get::<_,String>(0)?,"client_id":r.get::<_,String>(1)?,"decision":parse(r.get(2)?)?,"status":r.get::<_,Option<u16>>(3)?,"result":r.get::<_,Option<String>>(4)?.map(parse).transpose()?})))?.collect::<rusqlite::Result<Vec<_>>>()?);
    row["base_available"] = json!(conflict.base_available());
    Ok(Reply::ok(json!({"conflict_api_version":1,"conflict":row})))
}

// A materialization conflicts on the series viewing version, but an existing
// occurrence has its own authority. Preserve that distinction in the review.
fn occurrence_candidates(
    c: &Connection,
    conflict: &Conflict,
    detail: &mut Value,
) -> Result<(), ApiError> {
    use crate::modules::time::todo_series::{Mutation, Operation, TodoSeries, occurrence_id};
    if conflict.entity_type != "todo_series" {
        return Ok(());
    }
    let request: Mutation =
        serde_json::from_value(conflict.command.clone()).map_err(|_| ApiError::internal())?;
    let Operation::Materialize { date, .. } = &request.operation else {
        return Ok(());
    };
    let receipt: String = c.query_row(
        "SELECT response_json FROM todo_series_requests WHERE device_id=?1 AND request_id=?2",
        (&conflict.client_id, &conflict.request_id),
        |r| r.get(0),
    )?;
    let receipt: Value = serde_json::from_str(&receipt).map_err(|_| ApiError::internal())?;
    detail["occurrence_remote"] = receipt["todo"].clone();
    detail["occurrence_current"] = historical(
        c,
        "todo",
        &occurrence_id(&request.todo_series_id, date),
        None,
    )?;
    // No existing Todo is supplied: this is only the original creation candidate,
    // never a replacement command for the independently materialized occurrence.
    detail["occurrence_local"] = json!(
        serde_json::from_value::<TodoSeries>(conflict.base.clone())
            .ok()
            .and_then(|base| request.materialize(Some(&base), None).ok())
            .map(|(todo, _)| todo)
    );
    Ok(())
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
impl Decision {
    pub(crate) fn validate_current(
        &self,
        conflict: &Conflict,
        current: &Value,
    ) -> Result<(), ApiError> {
        if conflict.entity_type == "vault"
            && self.action != "keep_remote"
            && current["data"].is_object()
        {
            let candidate = &self
                .command
                .as_ref()
                .ok_or_else(|| ApiError::bad_request("decision_command_required"))?["operation"]["data"];
            if conflict.entity_id == "vault-header" {
                if candidate["kdf"]["salt"] == current["data"]["kdf"]["salt"]
                    || candidate["wrap"]["iv"] == current["data"]["wrap"]["iv"]
                    || candidate["wrap"]["ciphertext"] == current["data"]["wrap"]["ciphertext"]
                {
                    return Err(ApiError::bad_request("vault_fresh_wrap_required"));
                }
            } else if self.action == "recreate"
                && ["revision_id", "iv", "ciphertext"]
                    .iter()
                    .any(|key| candidate[*key] == current["data"][*key])
            {
                return Err(ApiError::bad_request("vault_reencrypt_required"));
            }
        }
        Ok(())
    }
    pub(crate) fn validate_form(&self) -> Result<(), ApiError> {
        if !valid_id(&self.decision_id)
            || self.expected_version < 0
            || !self.confirm
            || !matches!(self.action.as_str(), "keep_remote" | "submit" | "recreate")
        {
            return Err(ApiError::bad_request("invalid_conflict_decision"));
        }
        Ok(())
    }

    // Validate the original decision envelope without rewriting its embedded command.
    // The canonical domain form is used to verify any eventual business receipt.
    pub(crate) fn validated_command(
        &self,
        conflict: &Conflict,
    ) -> Result<Option<String>, ApiError> {
        if self.decision_id == conflict.request_id {
            return Err(ApiError::bad_request("new_decision_request_id_required"));
        }
        if self.action == "keep_remote" {
            if self.command.is_some() {
                return Err(ApiError::bad_request("unexpected_command"));
            }
            return Ok(None);
        }
        if !conflict.base_available() {
            return Err(ApiError::conflict("common_base_unavailable"));
        }
        let command = self
            .command
            .as_ref()
            .ok_or_else(|| ApiError::bad_request("decision_command_required"))?;
        let kind = &conflict.entity_type;
        let target = entity_id(kind, command)
            .ok_or_else(|| ApiError::bad_request("invalid_decision_command"))?;
        let canonical = canonical_command(kind, command.clone())?;
        let recreate = self.action == "recreate";
        let version = if recreate { 0 } else { self.expected_version };
        if command["request_id"] != self.decision_id || command["base_version"] != version {
            return Err(ApiError::bad_request("decision_identity_mismatch"));
        }
        if recreate && target == conflict.entity_id {
            return Err(ApiError::bad_request("new_entity_id_required"));
        }
        if !recreate && target != conflict.entity_id {
            return Err(ApiError::bad_request("decision_entity_mismatch"));
        }
        if kind == "mail" {
            let operation = command["operation"]["type"].as_str().unwrap_or("");
            if !matches!(
                operation,
                "create_draft" | "replace_draft" | "delete_draft" | "annotate" | "update_account"
            ) || (recreate && operation != "create_draft")
            {
                return Err(ApiError::bad_request("mail_explicit_operation_required"));
            }
        }
        if kind == "vault" {
            let operation = &command["operation"];
            if conflict.entity_id == "vault-header" {
                if recreate || operation["type"] != "rewrap" {
                    return Err(ApiError::bad_request("vault_header_requires_rewrap"));
                }
            } else if recreate && operation["type"] != "put" {
                return Err(ApiError::bad_request("vault_reencrypt_required"));
            }
            // Reject reuse of every known candidate. The server still cannot authenticate AEAD.
            for known in [&conflict.base, &conflict.local, &conflict.remote] {
                self.validate_current(conflict, known)?;
            }
        }
        Ok(Some(canonical))
    }
}
pub(super) fn decide(
    tx: &Transaction<'_>,
    device: &Device,
    id: &str,
    d: Decision,
) -> Result<Reply, ApiError> {
    d.validate_form()?;
    let conflict = Conflict::read(tx, id)?;
    if conflict.generation != device.sync_generation {
        return Err(ApiError::conflict("conflict_generation_mismatch"));
    }
    d.validated_command(&conflict)?;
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
        if conflict.resolved {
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
    let conflict = Conflict::read(tx, id)?;
    let (generation,body,status,result):(String,String,Option<u16>,Option<String>)=tx.query_row("SELECT generation,decision_json,result_status,result_json FROM sync_decisions WHERE client_id=?1 AND id=?2 AND conflict_id=?3",(&device.device_id,&a.decision_id,id),|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?.ok_or_else(||ApiError::not_found("decision_not_found"))?;
    if generation != device.sync_generation || conflict.generation != device.sync_generation {
        return Err(ApiError::conflict("conflict_generation_mismatch"));
    }
    if let Some(status) = status {
        return Reply::from_cached(status, result.as_deref().ok_or_else(ApiError::internal)?);
    }
    if conflict.resolved {
        return Err(ApiError::conflict("conflict_already_resolved"));
    }
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    let d: Decision = serde_json::from_str(&body).map_err(|_| ApiError::internal())?;
    let kind = conflict.entity_type.as_str();
    if kind == "vault" {
        d.validated_command(&conflict)?;
    }
    let current = conflict.snapshot(tx, None)?;
    d.validate_current(&conflict, &current)?;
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
            "todo_series" => {
                crate::modules::time::todo_series::sync_command(tx, device.clone(), command)?
            }
            "finance" => crate::modules::finance::sync_command(tx, device.clone(), command)?,
            "vault" => crate::modules::vault::sync_command(tx, device.clone(), command)?,
            "mail" => crate::modules::mail::sync_command(tx, device.clone(), command)?,
            "material" => crate::modules::material::sync_command(tx, device.clone(), command)?,
            "project" => crate::modules::time::projects::sync_command(tx, device.clone(), command)?,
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
