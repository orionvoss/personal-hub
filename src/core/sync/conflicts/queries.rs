use super::*;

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
    scope: crate::core::identity::Scope,
    q: List,
) -> Result<Reply, ApiError> {
    if !q.after.is_empty() && !valid_id(&q.after) {
        return Err(ApiError::bad_request("invalid_cursor"));
    }
    let mut stmt=tx.prepare("SELECT id,entity_type,entity_id,client_id,request_id,reason,resolved FROM sync_conflicts WHERE id>?1 AND (?2 OR resolved=0) AND (?3='all' OR entity_type=?3 OR (?3='time' AND entity_type IN ('todo','event','series','project','todo_series'))) ORDER BY id LIMIT 51")?;
    let mut rows:Vec<Value>=stmt.query_map(rusqlite::params![q.after,q.include_resolved,scope.as_str()],|r|Ok(json!({"id":r.get::<_,String>(0)?,"entity_type":r.get::<_,String>(1)?,"entity_id":r.get::<_,String>(2)?,"client_id":r.get::<_,String>(3)?,"request_id":r.get::<_,String>(4)?,"reason":r.get::<_,String>(5)?,"resolved":r.get::<_,bool>(6)?})))?.collect::<rusqlite::Result<_>>()?;
    let more = rows.len() > 50;
    rows.truncate(50);
    Ok(Reply::ok(
        json!({"conflict_api_version":1,"next_after":rows.last().map(|r|r["id"].clone()),"has_more":more,"conflicts":rows}),
    ))
}
pub(in crate::core::sync) fn detail(
    tx: &Transaction<'_>,
    scope: crate::core::identity::Scope,
    id: &str,
    vault_page: bool,
) -> Result<Reply, ApiError> {
    let conflict = Conflict::read(tx, id)?;
    scope.check_entity(&conflict.entity_type)?;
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
