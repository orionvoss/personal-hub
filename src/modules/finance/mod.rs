//! Built-in finance authority.
mod balances;
mod bills;
mod commands;
pub(crate) mod http;
mod model;
mod money;
pub(crate) mod page;
mod queries;
mod rules;
mod storage;
pub(crate) mod validation;
pub(crate) use model::Snapshot;
pub(crate) use storage::decode_snapshot;
#[cfg(test)]
mod tests;
