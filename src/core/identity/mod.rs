//! Device identity, credential verification and authenticated transactions.
mod commands;
mod credentials;
pub(crate) mod http;
mod model;
mod provision;
mod transaction;
pub(crate) use commands::{Command, run};
pub(crate) use credentials::Credential;
use credentials::digest;
pub(crate) use model::{Device, valid_id};
pub(crate) use transaction::authorized;
