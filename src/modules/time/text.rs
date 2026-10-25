//! Shared title policy for the two existing time entities; preserve original text.
const TITLE_MAX_BYTES: usize = 1024;

pub(crate) fn valid_title(title: &str) -> bool {
    !title.trim().is_empty() && title.len() <= TITLE_MAX_BYTES && !title.contains('\0')
}
