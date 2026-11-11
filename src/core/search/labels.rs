//! Shared text helpers and domain label exports for search projections.
mod finance;
mod mail;

pub(super) use finance::finance_label;
pub(super) use mail::mail_label;

use super::*;

pub(super) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
pub(super) fn excerpt(s: &str) -> String {
    let mut chars = s.chars();
    let mut out: String = chars.by_ref().take(160).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}
pub(super) fn join(fields: &[&str]) -> String {
    fields
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" · ")
}
