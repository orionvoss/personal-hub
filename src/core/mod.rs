//! Shared infrastructure; concrete sync/backup adapters may read time snapshots.
pub(crate) mod backup;
pub(crate) mod config;
pub(crate) mod http;
pub(crate) mod identity;
pub(crate) mod storage;
pub(crate) mod sync;
