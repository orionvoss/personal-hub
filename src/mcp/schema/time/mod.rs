//! Schedule tool definitions, separate from shared tool construction.
use super::Catalog;
pub(super) mod fields;
mod queries;
mod writes;
pub(super) fn add_tools(c: &mut Catalog) {
    queries::add_tools(c);
    writes::add_tools(c);
}
