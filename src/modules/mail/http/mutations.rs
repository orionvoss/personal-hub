use super::{Body, body, change};
use crate::core::{
    http::{ApiError, Reply},
    storage::Database,
};
use crate::modules::mail::model::*;
use axum::{
    extract::{Path, State},
    http::HeaderMap,
};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewAccount {
    request_id: String,
    id: String,
    base_version: i64,
    provider: Provider,
    config_id: String,
    label: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AccountUpdate {
    request_id: String,
    base_version: i64,
    label: String,
    enabled: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewDraft {
    request_id: String,
    id: String,
    base_version: i64,
    data: DraftData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DraftUpdate {
    request_id: String,
    base_version: i64,
    data: DraftData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Version {
    request_id: String,
    base_version: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Annotation {
    request_id: String,
    base_version: i64,
    local: Local,
}
pub(super) async fn create_account(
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
pub(super) async fn update_account(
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
pub(super) async fn create_draft(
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
pub(super) async fn replace_draft(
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
pub(super) async fn delete_draft(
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
pub(super) async fn annotate(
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
pub(super) async fn command(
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
