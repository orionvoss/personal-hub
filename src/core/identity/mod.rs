//! Single-owner login; client progress and idempotency outlive access sessions.
mod commands;
mod context;
mod credentials;
pub(crate) mod http;
mod key;
mod login;
mod model;
mod provision;
mod scope;
mod transaction;
pub(crate) use commands::{Command, run};
pub(crate) use credentials::Credential;
use credentials::{digest, now};
pub(crate) use key::read as read_access_key;
pub(crate) use model::{Device, valid_id};
pub(crate) use scope::Scope;
pub(crate) use transaction::authorize_oauth_session;
pub(crate) use transaction::authorized;
