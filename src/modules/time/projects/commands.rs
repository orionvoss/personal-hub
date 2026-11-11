use super::model::{Mutation, Project};
use crate::core::{
    http::{ApiError, Reply},
    identity::Device,
};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::json;

pub(super) fn mutate(
    tx: &Transaction<'_>,
    device: Device,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    device.sync_scope.check_entity("project")?;
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    request.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    let cached=tx.query_row("SELECT request_json,response_status,response_json FROM project_requests WHERE device_id=?1 AND request_id=?2",
        (&device.device_id,&request.request_id),|r|Ok((r.get::<_,String>(0)?,r.get::<_,u16>(1)?,r.get::<_,String>(2)?))).optional()?;
    if let Some((prior, status, body)) = cached {
        if prior != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    let current = tx
        .query_row(
            "SELECT id,version,deleted,data FROM time_projects WHERE id=?1",
            [&request.project_id],
            Project::from_row,
        )
        .optional()?;
    let reference: i64 = tx.query_row(
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
        [],
        |r| r.get(0),
    )?;
    let graph = super::super::relations::Graph::load(tx)?;
    let reply = match request.apply(current.as_ref()).and_then(|p| {
        graph.check_project(&p)?;
        Ok(p)
    }) {
        Ok(project) => {
            let data = project
                .data
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(|_| ApiError::internal())?;
            tx.execute("INSERT INTO time_projects(id,version,deleted,data) VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET version=excluded.version,deleted=excluded.deleted,data=excluded.data",
                (&project.id,project.version,project.deleted,&data))?;
            tx.execute("INSERT INTO sync_changes(entity_type,project_id,version,deleted,project_data,device_id) VALUES('project',?1,?2,?3,?4,?5)",
                (&project.id,project.version,project.deleted,&data,&device.device_id))?;
            Reply::ok(json!({"project":project,"sequence":tx.last_insert_rowid()}))
        }
        Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
        Err(code) => Reply::conflict(json!({"error":code,"current":current})),
    };
    crate::core::sync::conflicts::capture(tx, &device.device_id, "project", &canonical, &reply)?;
    tx.execute("INSERT INTO project_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence) VALUES(?1,?2,?3,?4,?5,?6)",
        (&device.device_id,&request.request_id,canonical,reply.status.as_u16(),reply.body.to_string(),reference))?;
    Ok(reply)
}
