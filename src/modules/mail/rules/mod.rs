//! Pure validation and transitions shared by commands, conflicts and backup replay.
mod context;
mod data;
mod mutation;
mod snapshot;
mod version;
pub(crate) use version::RuleVersion;
#[cfg(test)]
mod tests;

use super::model::*;
use crate::core::identity::valid_id;
use std::collections::BTreeSet;

pub(crate) fn hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn text(value: &str, max: usize) -> bool {
    value.len() <= max && !value.contains('\0')
}
fn line(value: &str, max: usize) -> bool {
    text(value, max) && !value.chars().any(char::is_control)
}
fn remote(value: &str) -> bool {
    !value.is_empty() && line(value, 4096)
}
fn error(value: &Option<String>) -> bool {
    value.as_ref().is_none_or(|s| {
        !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    })
}
fn instant(value: &Option<String>) -> bool {
    value
        .as_ref()
        .is_none_or(|s| chrono::DateTime::parse_from_rfc3339(s).is_ok())
}
fn address(value: &Address) -> bool {
    line(&value.name, 512)
        && !value.address.is_empty()
        && line(&value.address, 320)
        && value.address.contains('@')
}
fn addresses(value: &[Address]) -> bool {
    value.len() <= 100 && value.iter().all(address)
}
fn tags(value: &[String]) -> bool {
    value.len() <= 32
        && value.iter().all(|s| !s.is_empty() && line(s, 64))
        && value.iter().collect::<BTreeSet<_>>().len() == value.len()
}
fn links(value: &[Link]) -> bool {
    value.len() <= 32
        && value.iter().all(|s| {
            valid_id(&s.id)
                && matches!(
                    s.kind.as_str(),
                    "todo" | "project" | "event" | "finance" | "material" | "mail"
                )
        })
        && value
            .iter()
            .map(|s| (&s.kind, &s.id))
            .collect::<BTreeSet<_>>()
            .len()
            == value.len()
}
fn url(value: &str) -> bool {
    reqwest::Url::parse(value).is_ok_and(|u| {
        matches!(u.scheme(), "https" | "http")
            && u.host_str().is_some()
            && u.username().is_empty()
            && u.password().is_none()
    })
}
