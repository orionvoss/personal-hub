//! Repeating series HTTP endpoints and transactional command writes.
use super::{List, Mutation, Operation, Rule, queries};
use crate::{
    core::{
        http::{ApiError, Reply, validate_query},
        identity::{self as auth, Credential, Device, Scope},
        storage::Database,
        sync,
    },
    modules::time::events::EventData,
};
use axum::{
    Json, Router,
    extract::{
        Path, Query, RawQuery, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
    routing::get,
};
use rusqlite::{OptionalExtension, Transaction};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    request_id: String,
    id: String,
    base_version: i64,
    data: EventData,
    rule: Rule,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace {
    request_id: String,
    base_version: i64,
    data: EventData,
    rule: Rule,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    request_id: String,
    base_version: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplaceInstance {
    request_id: String,
    base_version: i64,
    data: EventData,
}
pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/event-series", get(list_handler).post(create_handler))
        .route("/event-series/{id}/exceptions", get(exceptions_handler))
        .route(
            "/event-series/{id}/instances/{position}/restore",
            axum::routing::post(restore_instance_handler),
        )
        .route(
            "/event-series/{id}",
            get(read_handler)
                .put(replace_handler)
                .delete(delete_handler),
        )
        .route(
            "/event-series/{id}/instances/{position}",
            get(read_instance_handler)
                .put(replace_instance_handler)
                .delete(cancel_instance_handler),
        )
}
async fn create_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Create>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                series_id: r.id,
                base_version: r.base_version,
                operation: Operation::Create {
                    event: r.data,
                    rule: r.rule,
                },
            },
        )
    })
    .await
}
async fn replace_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Replace>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_series_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                series_id: id,
                base_version: r.base_version,
                operation: Operation::Replace {
                    event: r.data,
                    rule: r.rule,
                },
            },
        )
    })
    .await
}
async fn delete_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Delete>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_series_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                series_id: id,
                base_version: r.base_version,
                operation: Operation::Delete {},
            },
        )
    })
    .await
}
async fn read_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_series_id"))?;
        queries::read(tx, &id)
    })
    .await
}
async fn read_instance_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    path: Result<Path<(String, u32)>, PathRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Path((id, position)) =
            path.map_err(|_| ApiError::bad_request("invalid_instance_position"))?;
        queries::read_instance(tx, &id, position)
    })
    .await
}
async fn replace_instance_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    path: Result<Path<(String, u32)>, PathRejection>,
    body: Result<Json<ReplaceInstance>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Path((id, position)) =
            path.map_err(|_| ApiError::bad_request("invalid_instance_position"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                series_id: id,
                base_version: r.base_version,
                operation: Operation::ReplaceInstance {
                    position,
                    data: r.data,
                },
            },
        )
    })
    .await
}
async fn cancel_instance_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    path: Result<Path<(String, u32)>, PathRejection>,
    body: Result<Json<Delete>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Path((id, position)) =
            path.map_err(|_| ApiError::bad_request("invalid_instance_position"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                series_id: id,
                base_version: r.base_version,
                operation: Operation::CancelInstance { position },
            },
        )
    })
    .await
}

async fn list_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
    query: Result<Query<List>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        validate_query(raw.as_deref()).map_err(ApiError::bad_request)?;
        let Query(query) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        queries::list(tx, query)
    })
    .await
}
async fn exceptions_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    RawQuery(raw): RawQuery,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        if raw.as_deref().is_some_and(|query| !query.is_empty()) {
            return Err(ApiError::bad_request("invalid_query"));
        }
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_series_id"))?;
        queries::exceptions(tx, &id)
    })
    .await
}
async fn restore_instance_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    path: Result<Path<(String, u32)>, PathRejection>,
    RawQuery(raw): RawQuery,
    body: Result<Json<Delete>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        if raw.as_deref().is_some_and(|query| !query.is_empty()) {
            return Err(ApiError::bad_request("invalid_query"));
        }
        let Path((id, position)) =
            path.map_err(|_| ApiError::bad_request("invalid_instance_position"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                series_id: id,
                base_version: r.base_version,
                operation: Operation::RestoreInstance { position },
            },
        )
    })
    .await
}

pub(super) fn mutate(
    tx: &Transaction<'_>,
    device: Device,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    device.sync_scope.check(Scope::Time)?;
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    request.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    let cached=tx.query_row("SELECT request_json,response_status,response_json FROM series_requests WHERE device_id=?1 AND request_id=?2",
        (&device.device_id,&request.request_id),|r|Ok((r.get::<_,String>(0)?,r.get::<_,u16>(1)?,r.get::<_,String>(2)?))).optional()?;
    if let Some((prior, status, body)) = cached {
        if prior != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    let current = queries::find(tx, &request.series_id)?;
    let reply = match request.apply(current.as_ref()) {
        Ok(series) => {
            // Keep canonicalization and historical receipt verification on the stored range.
            if let Some(data) = &series.data {
                let prior = current.as_ref().and_then(|series| series.data.as_ref());
                data.rule
                    .validate_write_interval(prior.map(|data| &data.rule))
                    .map_err(ApiError::bad_request)?;
            }
            let data = series
                .data
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(|_| ApiError::internal())?;
            tx.execute("INSERT INTO calendar_series(id,version,deleted,data) VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET version=excluded.version,deleted=excluded.deleted,data=excluded.data",
                (&series.id,series.version,series.deleted,&data))?;
            tx.execute("INSERT INTO sync_changes(entity_type,series_id,version,deleted,series_data,device_id) VALUES('series',?1,?2,?3,?4,?5)",
                (&series.id,series.version,series.deleted,&data,&device.device_id))?;
            Reply::ok(json!({"series":series,"sequence":tx.last_insert_rowid()}))
        }
        Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
        Err(code) => Reply::conflict(json!({"error":code,"current":current})),
    };
    crate::core::sync::conflicts::capture(
        tx,
        &device.device_id,
        &super::SYNC_ENTITY,
        &canonical,
        &reply,
    )?;
    tx.execute("INSERT INTO series_requests(device_id,request_id,request_json,response_status,response_json) VALUES(?1,?2,?3,?4,?5)",
        (&device.device_id,&request.request_id,canonical,reply.status.as_u16(),reply.body.to_string()))?;
    Ok(reply)
}
