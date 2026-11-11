//! Explicit, bounded mail jobs. A stored receipt is never a trigger to resend.
mod auth;
mod dispatch;
mod drafts;
mod gmail;
mod hosted;
mod jobs;
mod source;
mod state;
mod sync;

pub(crate) use jobs::{execute, recover_inflight, shutdown};

use super::providers::ProviderError;
use crate::core::http::ApiError;

fn local(_: ApiError) -> ProviderError {
    ProviderError::new("mail_local_operation_failed").uncertain()
}
