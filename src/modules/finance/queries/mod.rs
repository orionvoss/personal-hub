//! Bounded read views. Persistence codecs and SQL Book live in finance::storage.
mod accounts;
mod reference;
mod summary;
mod transactions;
pub(super) use accounts::{Accounts, accounts, read};
pub(super) use reference::{amount, high, reference};
pub(super) use summary::{Month, summary};
pub(super) use transactions::{Filter, categories, transactions};
fn page_size() -> usize {
    50
}
