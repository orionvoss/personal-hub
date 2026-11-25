//! Formal mail routes and shared authenticated mutation handling.
use super::{
    Action, DraftData, Kind, Local, Mutation, Operation, Provider, commands, config::Config,
    driver, hosted_auth, oauth, queries, rules, secrets::Secrets, storage,
};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential, Scope},
    storage::Database,
    sync,
};
use axum::{
    Json, Router,
    body::Bytes,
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
        .route("/mail/config", get(config))
        .route("/mail/objects/{id}", get(read))
        .route("/mail/accounts", get(accounts).post(create_account))
        .route("/mail/accounts/{id}", get(read).put(update_account))
        .route("/mail/folders", get(folders))
        .route("/mail/messages", get(messages))
        .route("/mail/messages/{id}", get(read))
        .route("/mail/messages/{id}/local", axum::routing::put(annotate))
        .route("/mail/messages/{id}/content", get(content))
        .route("/mail/drafts", get(drafts).post(create_draft))
        .route(
            "/mail/drafts/{id}",
            get(read).put(replace_draft).delete(delete_draft),
        )
        .route("/mail/operations", get(operations).post(queue))
        .route("/mail/operations/{id}", get(read))
        .route("/mail/operations/{id}/execute", post(execute))
        .route("/mail/operations/{id}/resolve", post(resolve))
        .route("/mail/commands", post(command))
        .route("/mail/accounts/{id}/oauth/start", post(oauth_start))
        .route("/mail/oauth/callback", get(oauth_callback))
        .route("/mail/accounts/{id}/cloud/authorize", post(cloud_authorize))
        .route("/mail/accounts/{id}/cloud/select", post(cloud_select))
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
        .merge(
            Router::new()
                .route("/mail/blobs", post(upload))
                .layer(DefaultBodyLimit::max(2 * 1024 * 1024)),
        )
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
        device.sync_scope.check(Scope::Mail)?;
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
    identity::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Mail)?;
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
    identity::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Mail)?;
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
            identity::authorized(db, cred, move |tx, device| {
                sync::check_generation(&headers, &device)?;
                device.sync_scope.check(Scope::Mail)?;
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
list!(drafts, Draft);
list!(operations, Operation);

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
struct NewDraft {
    request_id: String,
    id: String,
    base_version: i64,
    data: DraftData,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftUpdate {
    request_id: String,
    base_version: i64,
    data: DraftData,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Version {
    request_id: String,
    base_version: i64,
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

async fn create_draft(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    b: Body<NewDraft>,
) -> Result<Reply, ApiError> {
    change(
        db,
        headers,
        body(b).map(|r| Mutation {
            request_id: r.request_id,
            mail_object_id: r.id,
            base_version: r.base_version,
            operation: Operation::CreateDraft { data: r.data },
        }),
    )
    .await
}

async fn replace_draft(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<DraftUpdate>,
) -> Result<Reply, ApiError> {
    change(
        db,
        headers,
        body(b).map(|r| Mutation {
            request_id: r.request_id,
            mail_object_id: id,
            base_version: r.base_version,
            operation: Operation::ReplaceDraft { data: r.data },
        }),
    )
    .await
}

async fn delete_draft(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<Version>,
) -> Result<Reply, ApiError> {
    change(
        db,
        headers,
        body(b).map(|r| Mutation {
            request_id: r.request_id,
            mail_object_id: id,
            base_version: r.base_version,
            operation: Operation::DeleteDraft {},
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
    change(
        db,
        headers,
        body(b).and_then(|r| {
            if matches!(
                r.operation,
                Operation::Queue { .. } | Operation::Execute {} | Operation::Resolve { .. }
            ) {
                return Err(ApiError::bad_request("mail_explicit_operation_required"));
            }
            Ok(r)
        }),
    )
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Queue {
    request_id: String,
    id: String,
    base_version: i64,
    account_id: String,
    action: Action,
    confirm: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Execute {
    request_id: String,
    base_version: i64,
    confirm: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Resolve {
    request_id: String,
    base_version: i64,
    resolution: String,
    confirm: bool,
}

async fn queue(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    b: Body<Queue>,
) -> Result<Reply, ApiError> {
    change(
        db,
        headers,
        body(b).and_then(|r| {
            if !r.confirm {
                return Err(ApiError::bad_request("mail_confirmation_required"));
            }
            Ok(Mutation {
                request_id: r.request_id,
                mail_object_id: r.id,
                base_version: r.base_version,
                operation: Operation::Queue {
                    account_id: r.account_id,
                    action: r.action,
                },
            })
        }),
    )
    .await
}

async fn execute(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<Execute>,
) -> Result<Reply, ApiError> {
    Credential::from_headers(&headers)?;
    let r = body(b)?;
    if !r.confirm {
        return Err(ApiError::bad_request("mail_confirmation_required"));
    }
    driver::execute(
        db,
        headers,
        Mutation {
            request_id: r.request_id,
            mail_object_id: id,
            base_version: r.base_version,
            operation: Operation::Execute {},
        },
    )
    .await
}

async fn resolve(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<Resolve>,
) -> Result<Reply, ApiError> {
    change(
        db,
        headers,
        body(b).and_then(|r| {
            if !r.confirm {
                return Err(ApiError::bad_request("mail_confirmation_required"));
            }
            Ok(Mutation {
                request_id: r.request_id,
                mail_object_id: id,
                base_version: r.base_version,
                operation: Operation::Resolve {
                    resolution: r.resolution,
                },
            })
        }),
    )
    .await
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
    identity::authorized(db, credential, move |_, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Mail)?;
        let c = Config::load().map_err(oauth::provider_error)?;
        Ok(Reply::ok(json!({
            "graph": c.graph.is_some(),
            "gmail": c.gmail.is_some(),
            "hosted": c.hosted.is_some(),
            "hosted_domains": c.hosted.as_ref().map(|h| h.domains.clone()).unwrap_or_default(),
            "hosted_provisioning": c.hosted.as_ref().is_some_and(|h| h.binary.is_file() && h.config_file.is_file()),
            "cloud_origins": c.cloud_origins.iter().map(|u| u.origin().ascii_serialization()).collect::<Vec<_>>(),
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

async fn cloud_authorize(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<oauth::CloudLogin>,
) -> Result<Reply, ApiError> {
    Credential::from_headers(&headers)?;
    oauth::cloud_authorize(db, headers, id, body(b)?).await
}

async fn cloud_select(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<oauth::CloudSelect>,
) -> Result<Reply, ApiError> {
    Credential::from_headers(&headers)?;
    oauth::cloud_select(db, headers, id, body(b)?).await
}

async fn upload(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    identity::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Mail)?;
        if headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            != Some("application/octet-stream")
        {
            return Err(ApiError::bad_request("mail_blob_content_type"));
        }
        if device.sync_scope.as_str() != "all" && device.baseline_required {
            return Err(ApiError::conflict("baseline_required"));
        }
        Ok(Reply::ok(
            serde_json::to_value(storage::put_blob(tx, &bytes)?)
                .map_err(|_| ApiError::internal())?,
        ))
    })
    .await
}

async fn download(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(hash): Path<String>,
) -> Result<Response, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    let bytes = identity::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Mail)?;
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
