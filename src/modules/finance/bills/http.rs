use super::queries;
use crate::core::{
    http::{ApiError, Reply},
    identity::{self as auth, Credential},
    storage::Database,
    sync,
};
use axum::{
    Router,
    extract::{
        Path, Query, RawQuery, State,
        rejection::{PathRejection, QueryRejection},
    },
    http::HeaderMap,
    routing::get,
};
use std::sync::Arc;
pub(in crate::modules::finance) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/finance/bills", get(plans))
        .route("/finance/bill-periods", get(periods))
        .route("/finance/bills/{id}/periods/{month}", get(detail))
}
macro_rules! query_handler {
    ($name:ident,$ty:ty,$action:path) => {
        async fn $name(
            State(db): State<Arc<Database>>,
            headers: HeaderMap,
            RawQuery(raw): RawQuery,
            q: Result<Query<$ty>, QueryRejection>,
        ) -> Result<Reply, ApiError> {
            let credential = Credential::from_headers(&headers)?;
            auth::authorized(db, credential, move |tx, device| {
                sync::check_generation(&headers, &device)?;
                device.sync_scope.check_entity("finance")?;
                crate::modules::time::search::validate_query(raw.as_deref())
                    .map_err(ApiError::bad_request)?;
                let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_bill_query"))?;
                $action(tx, q)
            })
            .await
        }
    };
}
query_handler!(plans, queries::Plans, queries::plans);
query_handler!(periods, queries::Periods, queries::periods);
async fn detail(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    path: Result<Path<(String, String)>, PathRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("finance")?;
        let Path((id, month)) = path.map_err(|_| ApiError::bad_request("invalid_bill_identity"))?;
        queries::detail(tx, &id, &month)
    })
    .await
}
