use super::{Body, body, change};
use crate::core::{
    http::{ApiError, Reply},
    identity::Credential,
    storage::Database,
};
use crate::modules::mail::{driver, model::*};
use axum::{
    extract::{Path, State},
    http::HeaderMap,
};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Queue {
    request_id: String,
    id: String,
    base_version: i64,
    account_id: String,
    action: Action,
    confirm: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Execute {
    request_id: String,
    base_version: i64,
    confirm: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Resolve {
    request_id: String,
    base_version: i64,
    resolution: String,
    confirm: bool,
}
pub(super) async fn queue(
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
pub(super) async fn execute(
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
pub(super) async fn resolve(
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
