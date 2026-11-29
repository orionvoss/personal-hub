use super::EntityAdapter;
use crate::core::{
    http::{ApiError, Reply},
    identity::{self as auth, Credential, Scope},
    storage::Database,
};
use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
    routing::{get, post},
};
use std::sync::Arc;

pub(crate) fn routes(entities: &'static [&'static EntityAdapter]) -> Router<Arc<Database>> {
    Router::new()
        .route("/sync/push", post(push))
        .route(
            "/sync/changes",
            get(move |state, headers, query| pull(state, headers, query, entities)),
        )
        .route("/sync/ack", post(ack))
        .route(
            "/sync/modules/{scope}/changes",
            get(move |state, headers, scope, query| {
                module_pull(state, headers, scope, query, entities)
            }),
        )
        .route("/sync/modules/{scope}/ack", post(module_ack))
        .route(
            "/sync/conflicts",
            get(move |state, headers, q| conflict_list(state, headers, q, entities)),
        )
        .route(
            "/sync/conflicts/{id}",
            get(move |state, headers, path| conflict_detail(state, headers, path, entities)),
        )
        .route(
            "/sync/conflicts/{id}/decision",
            post(move |state, headers, path, body| {
                conflict_decide(state, headers, path, body, entities)
            })
            .layer(DefaultBodyLimit::max(512 * 1024)),
        )
        .route(
            "/sync/conflicts/{id}/apply",
            post(move |state, headers, path, body| {
                conflict_apply(state, headers, path, body, entities)
            }),
        )
        .route(
            "/sync/history/{kind}/{id}",
            get(move |state, headers, path, q| history(state, headers, path, q, entities)),
        )
}

pub(crate) fn dedicated_conflict_routes(
    prefix: &str,
    entities: &'static [&'static EntityAdapter; 1],
    wrong_kind_error: &'static str,
) -> Router<Arc<Database>> {
    let expected = entities[0];
    let single: &'static [&'static EntityAdapter] = entities.as_slice();
    Router::new()
        .route(
            &format!("{prefix}/{{id}}"),
            get(move |state, headers, path| {
                dedicated_detail(state, headers, path, single, expected, wrong_kind_error)
            }),
        )
        .route(
            &format!("{prefix}/{{id}}/decision"),
            post(move |state, headers, path, body| {
                dedicated_decide(
                    state,
                    headers,
                    path,
                    body,
                    single,
                    expected,
                    wrong_kind_error,
                )
            }),
        )
        .route(
            &format!("{prefix}/{{id}}/apply"),
            post(move |state, headers, path, body| {
                dedicated_apply(
                    state,
                    headers,
                    path,
                    body,
                    single,
                    expected,
                    wrong_kind_error,
                )
            }),
        )
}

fn check_ordinary_channel(
    tx: &rusqlite::Transaction<'_>,
    entities: &'static [&'static EntityAdapter],
    scope: Scope,
    id: &str,
) -> Result<(), ApiError> {
    let conflict = super::conflicts::Conflict::read(tx, id)?;
    if let Some(entity) = super::find_entity(entities, &conflict.entity_type) {
        scope.check(entity.scope)?;
        if let Some(reject) = entity.dedicated_channel_reject {
            return Err(ApiError::bad_request(reject));
        }
    }
    Ok(())
}

fn check_dedicated_channel(
    tx: &rusqlite::Transaction<'_>,
    id: &str,
    expected: &'static EntityAdapter,
    wrong_kind_error: &'static str,
) -> Result<(), ApiError> {
    let conflict = super::conflicts::Conflict::read(tx, id)?;
    if conflict.entity_type != expected.entity_type {
        return Err(ApiError::bad_request(wrong_kind_error));
    }
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryQuery {
    version: i64,
}

async fn history(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
    q: Result<Query<HistoryQuery>, QueryRejection>,
    entities: &'static [&'static EntityAdapter],
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        let entity = super::find_entity(entities, &kind);
        match entity {
            Some(entity) => device.sync_scope.check(entity.scope)?,
            None if !device.sync_scope.is_all() => {
                return Err(ApiError::conflict("sync_scope_mismatch"));
            }
            None => {}
        }
        let version = q
            .map_err(|_| ApiError::bad_request("invalid_query"))?
            .0
            .version;
        if !crate::core::identity::valid_id(&id) || version < 0 {
            return Err(ApiError::bad_request("invalid_history_target"));
        }
        let entity = entity.ok_or_else(|| ApiError::bad_request("invalid_entity_type"))?;
        let snapshot = super::conflicts::historical_entity(tx, entity, &id, Some(version))?;
        if snapshot.is_null() && version > 0 {
            return Err(ApiError::not_found("common_base_unavailable"));
        }
        Ok(Reply::ok(
            serde_json::json!({"snapshot":snapshot,"entity_type":kind,"version":version}),
        ))
    })
    .await
}

async fn conflict_list(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<super::conflicts::List>, QueryRejection>,
    entities: &'static [&'static EntityAdapter],
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        super::conflicts::list(
            tx,
            entities,
            device.sync_scope,
            q.map_err(|_| ApiError::bad_request("invalid_query"))?.0,
        )
    })
    .await
}

async fn conflict_detail(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    entities: &'static [&'static EntityAdapter],
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        super::conflicts::detail(tx, entities, device.sync_scope, &id, false)
    })
    .await
}

async fn conflict_decide(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<super::conflicts::Decision>, JsonRejection>,
    entities: &'static [&'static EntityAdapter],
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        check_ordinary_channel(tx, entities, device.sync_scope, &id)?;
        super::conflicts::decide(
            tx,
            entities,
            &device,
            &id,
            body.map_err(|_| ApiError::bad_request("invalid_json"))?.0,
        )
    })
    .await
}

async fn conflict_apply(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<super::conflicts::Apply>, JsonRejection>,
    entities: &'static [&'static EntityAdapter],
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        check_ordinary_channel(tx, entities, device.sync_scope, &id)?;
        super::conflicts::apply(
            tx,
            entities,
            device,
            &id,
            body.map_err(|_| ApiError::bad_request("invalid_json"))?.0,
        )
    })
    .await
}

async fn dedicated_detail(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    entities: &'static [&'static EntityAdapter],
    expected: &'static EntityAdapter,
    wrong_kind_error: &'static str,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        device.sync_scope.check(expected.scope)?;
        check_dedicated_channel(tx, &id, expected, wrong_kind_error)?;
        super::conflicts::detail(tx, entities, device.sync_scope, &id, true)
    })
    .await
}

async fn dedicated_decide(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<super::conflicts::Decision>, JsonRejection>,
    entities: &'static [&'static EntityAdapter],
    expected: &'static EntityAdapter,
    wrong_kind_error: &'static str,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        device.sync_scope.check(expected.scope)?;
        check_dedicated_channel(tx, &id, expected, wrong_kind_error)?;
        super::conflicts::decide(
            tx,
            entities,
            &device,
            &id,
            body.map_err(|_| ApiError::bad_request("invalid_json"))?.0,
        )
    })
    .await
}

async fn dedicated_apply(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<super::conflicts::Apply>, JsonRejection>,
    entities: &'static [&'static EntityAdapter],
    expected: &'static EntityAdapter,
    wrong_kind_error: &'static str,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        device.sync_scope.check(expected.scope)?;
        check_dedicated_channel(tx, &id, expected, wrong_kind_error)?;
        super::conflicts::apply(
            tx,
            entities,
            device,
            &id,
            body.map_err(|_| ApiError::bad_request("invalid_json"))?.0,
        )
    })
    .await
}

async fn push(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<super::Push>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        super::check_generation(&headers, &device)?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::push(transaction, device, request)
    })
    .await
}

async fn pull(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    query: Result<Query<super::Pull>, QueryRejection>,
    entities: &'static [&'static EntityAdapter],
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        super::check_generation(&headers, &device)?;
        let Query(query) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        super::changes::pull(transaction, entities, device, query)
    })
    .await
}

async fn ack(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<super::Ack>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        super::check_generation(&headers, &device)?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::changes::ack(transaction, device, request)
    })
    .await
}

async fn module_pull(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    scope: Result<Path<Scope>, PathRejection>,
    query: Result<Query<super::Pull>, QueryRejection>,
    entities: &'static [&'static EntityAdapter],
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        let Path(scope) = scope.map_err(|_| ApiError::bad_request("invalid_sync_scope"))?;
        super::changes::check_module_request(&headers, &device, scope)?;
        let Query(query) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        super::changes::module_pull(tx, entities, device, query)
    })
    .await
}

async fn module_ack(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    scope: Result<Path<Scope>, PathRejection>,
    body: Result<Json<super::Ack>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        let Path(scope) = scope.map_err(|_| ApiError::bad_request("invalid_sync_scope"))?;
        super::changes::check_module_request(&headers, &device, scope)?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::changes::module_ack(tx, device, request)
    })
    .await
}
