//! Binary composition: command selection, lifecycle and global HTTP routes.
mod assets;
mod cli;
mod home;
mod offline;
mod routes;
mod runtime;
mod upload_admission;
pub(crate) use runtime::entry;
