//! Shared replies and sanitized errors; app owns route composition.
mod assets;
pub(crate) use assets::asset;
mod error;
mod reply;
pub(crate) use error::ApiError;
pub(crate) use reply::Reply;
