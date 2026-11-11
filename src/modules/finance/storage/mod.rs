//! Finance persistence adapters; callers supply the existing transaction.
mod book;
mod codec;
pub(super) use book::{COLUMNS, SqlBook, row, row_with_raw};
pub(crate) use codec::decode_snapshot;
pub(super) use codec::{encode_snapshot, storage_data};
