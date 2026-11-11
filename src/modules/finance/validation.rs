//! Chronological replay, bounded by current state rather than history copies.
mod projections;
mod receipts;
mod replay;

pub(crate) use receipts::validate;
fn error(e: impl std::fmt::Display) -> String {
    format!("invalid finance backup: {e}")
}
