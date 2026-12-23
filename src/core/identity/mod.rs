//! Independent owner sessions share a receipt namespace within a database generation.
mod auth;
pub(crate) mod entry;
pub(crate) mod http;
mod key;
mod owner;

pub(crate) use auth::{
    BrowserBinding, Credential, authorize_oauth_session, authorized, authorized_read,
};
use auth::{digest, now};
use owner::random_hex;
pub(crate) use owner::{Command, read_auth_key, run};

use serde::Serialize;

#[derive(Clone, Serialize)]
pub(crate) struct OwnerContext {
    #[serde(skip)]
    csrf: Option<String>,
    pub(crate) receipt_namespace: String,
    pub(crate) sync_generation: String,
}

pub(crate) fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
}
