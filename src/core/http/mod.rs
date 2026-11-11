//! Shared replies and sanitized errors; app owns route composition.
mod assets;
pub(crate) use assets::{StaticAsset, asset, asset_routes};
mod error;
mod reply;
pub(crate) mod shared_assets;
mod size;
pub(crate) use error::ApiError;
pub(crate) use reply::Reply;
pub(crate) use size::json_bytes;
