//! Monthly plan authority, stable identities, handling, and read-only projections.
pub(super) mod http;
mod model;
mod queries;
mod rules;
mod schedule;
pub(super) use model::{Handling, Period, Plan, Terms};
pub(super) use rules::apply;
pub(super) use schedule::{
    due, month_number, month_string, period_id, transaction_id, validate_end,
};
#[cfg(test)]
mod tests;
