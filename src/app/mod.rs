//! Binary composition: command selection, lifecycle and global HTTP routes.
mod assets;
mod cli;
mod home;
mod offline;
mod routes;
mod runtime;
pub(crate) use runtime::entry;
