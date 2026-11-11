use super::{Mutation, Operation, TodoSeries, occurrence_id};
use crate::{
    core::{
        http::{ApiError, Reply},
        identity::Device,
    },
    modules::time::{relations::Graph, todos::Todo},
};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::json;
pub(super) fn mutate(
    tx: &Transaction<'_>,
    device: Device,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    device.sync_scope.check_entity("todo_series")?;
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    request.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    let prior=tx.query_row("SELECT request_json,response_status,response_json FROM todo_series_requests WHERE device_id=?1 AND request_id=?2",(&device.device_id,&request.request_id),|r|Ok((r.get::<_,String>(0)?,r.get::<_,u16>(1)?,r.get::<_,String>(2)?))).optional()?;
    if let Some((original, status, body)) = prior {
        if original != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    let current = tx
        .query_row(
            "SELECT id,version,deleted,data FROM todo_series WHERE id=?1",
            [&request.todo_series_id],
            TodoSeries::from_row,
        )
        .optional()?;
    let reference: i64 = tx.query_row(
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
        [],
        |r| r.get(0),
    )?;
    let graph = Graph::load(tx)?;
    let reply = if let Operation::Materialize { date, .. } = &request.operation {
        let id = occurrence_id(&request.todo_series_id, date);
        let existing=tx.query_row("SELECT id,version,deleted,title,completed,deadline,plan,relations,extra_plans,completed_at,source,skipped FROM todos WHERE id=?1",[&id],Todo::from_row).optional()?;
        match request
            .materialize(current.as_ref(), existing.as_ref())
            .and_then(|(todo, exists)| {
                if !exists {
                    graph.check_todo(&todo)?;
                }
                Ok((todo, exists))
            }) {
            Ok((todo, true)) => Reply::ok(json!({"todo":todo,"sequence":null,"existing":true})),
            Ok((todo, false)) => {
                let sequence = super::super::todos::store(tx, &device.device_id, &todo)?;
                Reply::ok(json!({"todo":todo,"sequence":sequence}))
            }
            Err("occurrence_already_materialized") => Reply::conflict(
                json!({"error":"occurrence_already_materialized","current":current,"todo":existing}),
            ),
            Err(code) => Reply::conflict(json!({"error":code,"current":current})),
        }
    } else {
        let has_instances: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM todos WHERE json_extract(source,'$.series_id')=?1)",
            [&request.todo_series_id],
            |r| r.get(0),
        )?;
        match request
            .apply(current.as_ref(), has_instances)
            .and_then(|series| {
                graph.check_todo_series(&series)?;
                Ok(series)
            }) {
            Ok(series) => {
                let encoded = series
                    .data
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()
                    .map_err(|_| ApiError::internal())?;
                tx.execute("INSERT INTO todo_series(id,version,deleted,data) VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET version=excluded.version,deleted=excluded.deleted,data=excluded.data",(&series.id,series.version,series.deleted,&encoded))?;
                tx.execute("INSERT INTO sync_changes(entity_type,todo_series_id,version,deleted,todo_series_data,device_id) VALUES('todo_series',?1,?2,?3,?4,?5)",(&series.id,series.version,series.deleted,&encoded,&device.device_id))?;
                Reply::ok(json!({"todo_series":series,"sequence":tx.last_insert_rowid()}))
            }
            Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
            Err(code) => Reply::conflict(json!({"error":code,"current":current})),
        }
    };
    crate::core::sync::conflicts::capture(
        tx,
        &device.device_id,
        "todo_series",
        &canonical,
        &reply,
    )?;
    tx.execute("INSERT INTO todo_series_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence) VALUES(?1,?2,?3,?4,?5,?6)",(&device.device_id,&request.request_id,canonical,reply.status.as_u16(),reply.body.to_string(),reference))?;
    Ok(reply)
}
