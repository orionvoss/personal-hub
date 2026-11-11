use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential},
    storage::Database,
    sync,
};
use crate::modules::mail::{model::Kind, queries};
use axum::{
    extract::{Path, Query, State, rejection::QueryRejection},
    http::HeaderMap,
};
use std::sync::Arc;

pub(super) async fn read(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    identity::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("mail")?;
        queries::read(tx, &id)
    })
    .await
}
pub(super) async fn content(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    identity::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("mail")?;
        queries::content(tx, &id)
    })
    .await
}
macro_rules! list {
    ($name:ident,$kind:ident) => {
        pub(super) async fn $name(
            State(db): State<Arc<Database>>,
            headers: HeaderMap,
            q: Result<Query<queries::List>, QueryRejection>,
        ) -> Result<Reply, ApiError> {
            let cred = Credential::from_headers(&headers)?;
            identity::authorized(db, cred, move |tx, device| {
                sync::check_generation(&headers, &device)?;
                device.sync_scope.check_entity("mail")?;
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
