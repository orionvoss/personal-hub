//! Binary composition: command selection, lifecycle and global HTTP routes.
mod cli;
mod routes;
mod runtime;
mod search;
pub(crate) use runtime::entry;
