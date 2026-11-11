//! Refresh only the authenticated provider credential; callers decide which reads may retry.
use crate::core::{http::ApiError, storage::Database};
use crate::modules::mail::{
    model::{AccountData, Data, OperationData, Provider},
    oauth,
    providers::{ProviderError, Result},
    storage,
};
use std::sync::Arc;
pub(super) async fn access_token(
    db: Arc<Database>,
    op: &OperationData,
    force: bool,
) -> Result<String> {
    let account_id = op.account_id.clone();
    let account = storage::internal(db.clone(), move |tx| {
        match storage::load(tx, &account_id)?.and_then(|s| s.data) {
            Some(Data::Account(
                a @ AccountData {
                    provider: Provider::Graph | Provider::Gmail,
                    enabled: true,
                    ..
                },
            )) => Ok(a),
            _ => Err(ApiError::bad_request("mail_authorization_required")),
        }
    })
    .await
    .map_err(|_| ProviderError::new("mail_authorization_required"))?;
    let credentials = oauth::credentials_with_refresh(db, op.account_id.clone(), &account, force)
        .await
        .map_err(|_| ProviderError::new("mail_authorization_required"))?;
    credentials["access_token"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| ProviderError::new("mail_authorization_required"))
}
