//! Full-stream application, private snapshot validation, and final link checks.
mod apply;
mod links;
mod pull;
mod validation;

pub(super) use validation::{compact_vault, valid, valid_cached};
