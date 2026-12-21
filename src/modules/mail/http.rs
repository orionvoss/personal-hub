//! Formal mail routes and shared authenticated mutation handling.
use super::{
    Kind, Local, Mutation, Operation, Provider, commands, config::Config, driver, hosted_auth,
    oauth, preview, queries, rules, secrets::Secrets, storage,
};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential, Scope},
    storage::Database,
    sync,
};
use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .merge(preview::routes())
        .route("/mail/config", get(config))
        .route("/mail/objects/{id}", get(read))
        .route("/mail/accounts", get(accounts).post(create_account))
        .route("/mail/accounts/{id}", get(read).put(update_account))
        .route("/mail/folders", get(folders))
        .route("/mail/messages", get(messages))
        .route("/mail/messages/{id}", get(read))
        .route("/mail/messages/{id}/local", axum::routing::put(annotate))
        .route("/mail/messages/{id}/content", get(content))
        .route(
            "/mail/accounts/{id}/sync",
            get(sync_status).post(trigger_sync),
        )
        .route("/mail/syncs", get(sync_statuses))
        .route("/mail/commands", post(command))
        .route("/mail/accounts/{id}/oauth/start", post(oauth_start))
        .route("/mail/oauth/callback", get(oauth_callback))
        .route(
            "/mail/accounts/{id}/hosted/provision",
            post(hosted_provision),
        )
        .route(
            "/mail/accounts/{id}/hosted/authorize",
            post(hosted_authorize),
        )
        .route("/mail/blobs/{hash}", get(download))
        .layer(DefaultBodyLimit::max(128 * 1024))
}

type Body<T> = Result<Json<T>, JsonRejection>;

fn body<T>(b: Body<T>) -> Result<T, ApiError> {
    b.map(|Json(v)| v)
        .map_err(|_| ApiError::bad_request("invalid_json"))
}

async fn change(
    db: Arc<Database>,
    headers: HeaderMap,
    request: Result<Mutation, ApiError>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Mail)?;
        commands::mutate(tx, device, request?)
    })
    .await
}

async fn read(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    identity::authorized_read(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Mail)?;
        queries::read(tx, &id)
    })
    .await
}

async fn content(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    identity::authorized_read(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Mail)?;
        queries::content(tx, &id)
    })
    .await
}

macro_rules! list {
    ($name:ident,$kind:ident) => {
        async fn $name(
            State(db): State<Arc<Database>>,
            headers: HeaderMap,
            q: Result<Query<queries::List>, QueryRejection>,
        ) -> Result<Reply, ApiError> {
            let cred = Credential::from_headers(&headers)?;
            identity::authorized_read(db, cred, move |tx, device| {
                sync::check_generation(&headers, &device)?;
                device.access_scope.check(Scope::Mail)?;
                let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
                queries::list(tx, Kind::$kind, q)
            })
            .await
        }
    };
}
list!(accounts, Account);
list!(folders, Folder);
list!(messages, Message);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewAccount {
    request_id: String,
    id: String,
    base_version: i64,
    provider: Provider,
    config_id: String,
    label: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountUpdate {
    request_id: String,
    base_version: i64,
    label: String,
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Annotation {
    request_id: String,
    base_version: i64,
    local: Local,
}

async fn create_account(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    b: Body<NewAccount>,
) -> Result<Reply, ApiError> {
    change(
        db,
        headers,
        body(b).map(|r| Mutation {
            request_id: r.request_id,
            mail_object_id: r.id,
            base_version: r.base_version,
            operation: Operation::CreateAccount {
                provider: r.provider,
                config_id: r.config_id,
                label: r.label,
            },
        }),
    )
    .await
}

async fn update_account(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<AccountUpdate>,
) -> Result<Reply, ApiError> {
    change(
        db,
        headers,
        body(b).map(|r| Mutation {
            request_id: r.request_id,
            mail_object_id: id,
            base_version: r.base_version,
            operation: Operation::UpdateAccount {
                label: r.label,
                enabled: r.enabled,
            },
        }),
    )
    .await
}

async fn annotate(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<Annotation>,
) -> Result<Reply, ApiError> {
    change(
        db,
        headers,
        body(b).map(|r| Mutation {
            request_id: r.request_id,
            mail_object_id: id,
            base_version: r.base_version,
            operation: Operation::Annotate { local: r.local },
        }),
    )
    .await
}

async fn command(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    b: Body<Mutation>,
) -> Result<Reply, ApiError> {
    change(db, headers, body(b)).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SyncRequest {
    request_id: String,
    confirm: bool,
}

async fn trigger_sync(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<SyncRequest>,
) -> Result<Reply, ApiError> {
    Credential::from_headers(&headers)?;
    let r = body(b)?;
    if !r.confirm {
        return Err(ApiError::bad_request("mail_confirmation_required"));
    }
    driver::trigger(db, headers, id, r.request_id).await
}

async fn sync_status(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    driver::status(db, headers, Some(id)).await
}

async fn sync_statuses(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
) -> Result<Reply, ApiError> {
    driver::status(db, headers, None).await
}

async fn hosted_provision(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<hosted_auth::Provision>,
) -> Result<Reply, ApiError> {
    Credential::from_headers(&headers)?;
    hosted_auth::provision(db, headers, id, body(b)?).await
}

async fn hosted_authorize(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<hosted_auth::Authorize>,
) -> Result<Reply, ApiError> {
    Credential::from_headers(&headers)?;
    hosted_auth::authorize(db, headers, id, body(b)?).await
}

async fn config(State(db): State<Arc<Database>>, headers: HeaderMap) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized_read(db, credential, move |_, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Mail)?;
        let c = Config::load().map_err(oauth::provider_error)?;
        Ok(Reply::ok(json!({
            "graph": c.graph.is_some(),
            "gmail": c.gmail.is_some(),
            "hosted": c.hosted.is_some(),
            "hosted_domains": c.hosted.as_ref().map(|h| h.domains.clone()).unwrap_or_default(),
            "hosted_provisioning": c.hosted.as_ref().and_then(|h| h.control.as_ref()).is_some_and(|c| c.binary.is_file() && c.config_file.is_file()),
            "credentials_ready": Secrets::load(&c).is_ok()
        })))
    })
    .await
}

async fn oauth_start(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<oauth::Start>,
) -> Result<Reply, ApiError> {
    Credential::from_headers(&headers)?;
    oauth::start(db, headers, id, body(b)?).await
}

async fn oauth_callback(
    State(db): State<Arc<Database>>,
    q: Result<Query<oauth::Callback>, QueryRejection>,
) -> Redirect {
    let result = match q {
        Ok(Query(q)) => oauth::callback(db, q).await,
        Err(_) => Err(ApiError::bad_request("invalid_query")),
    };
    Redirect::to(result.unwrap_or("/mail?authorization=failed"))
}

async fn download(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(hash): Path<String>,
) -> Result<Response, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    let bytes = identity::authorized_read(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Mail)?;
        if !rules::hash(&hash) {
            return Err(ApiError::bad_request("invalid_mail_blob_hash"));
        }
        storage::blob(tx, &hash)
    })
    .await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CONTENT_DISPOSITION, "attachment"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        bytes,
    )
        .into_response())
}
