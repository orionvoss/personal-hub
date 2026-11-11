//! Shared infrastructure with finite cross-domain sync, backup and search adapters.
#[cfg(target_os = "linux")]
pub(crate) mod backup;
#[cfg(target_os = "linux")]
pub(crate) mod config;
pub(crate) mod http;
pub(crate) mod identity;
#[cfg(target_os = "linux")]
pub(crate) mod search;
pub(crate) mod storage;
pub(crate) mod sync;
