use super::{commands, model::Mutation, queries};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self as auth, Credential},
    storage::Database,
    sync,
};
use axum::{
    Json, Router,
    extract::{
        Path, Query, RawQuery, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
    routing::{get, post},
};
use std::sync::Arc;
pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .merge(super::bills::http::routes())
        .route("/finance", get(index))
        .route("/assets/finance.js", get(js))
        .route("/assets/finance.css", get(css))
        .route("/finance/commands", post(mutate))
        .route("/finance/entries/{id}", get(read))
        .route("/finance/accounts", get(accounts))
        .route("/finance/transactions", get(transactions))
        .route("/finance/month", get(summary))
        .route("/finance/categories", get(categories))
}
async fn index() -> axum::response::Response {
    crate::core::http::asset(
        "text/html; charset=utf-8",
        include_str!("../../../web/finance.html"),
    )
}
async fn js() -> axum::response::Response {
    crate::core::http::asset(
        "text/javascript; charset=utf-8",
        include_str!("../../../web/finance.js"),
    )
}
async fn css() -> axum::response::Response {
    crate::core::http::asset(
        "text/css; charset=utf-8",
        include_str!("../../../web/finance.css"),
    )
}
async fn mutate(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Mutation>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        commands::mutate(tx, device, r)
    })
    .await
}
async fn read(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_finance_id"))?;
        queries::read(tx, &id)
    })
    .await
}
macro_rules! query_handler {
    ($name:ident,$query:ty,$action:path) => {
        async fn $name(
            State(db): State<Arc<Database>>,
            headers: HeaderMap,
            RawQuery(raw): RawQuery,
            q: Result<Query<$query>, QueryRejection>,
        ) -> Result<Reply, ApiError> {
            let credential = Credential::from_headers(&headers)?;
            auth::authorized(db, credential, move |tx, device| {
                sync::check_generation(&headers, &device)?;
                crate::modules::time::search::validate_query(raw.as_deref())
                    .map_err(ApiError::bad_request)?;
                let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_finance_query"))?;
                $action(tx, q)
            })
            .await
        }
    };
}
query_handler!(accounts, queries::Accounts, queries::accounts);
query_handler!(transactions, queries::Filter, queries::transactions);
query_handler!(summary, queries::Month, queries::summary);
async fn categories(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        queries::categories(tx)
    })
    .await
}
