//! Time owns todo and calendar rules and their authoritative tables.
//! Unified sync history contains immutable snapshots, not another writable model.
mod calendar;
pub(crate) mod dates;
pub(crate) mod events;
pub(crate) mod page;
pub(crate) mod projects;
pub(crate) mod recurrence;
pub(crate) mod relations;
pub(crate) mod todo_series;
pub(crate) mod todos;
pub(crate) mod validation;

#[cfg(target_os = "linux")]
pub(crate) const BACKUP_DOMAIN: crate::core::backup::BackupDomain =
    crate::core::backup::BackupDomain {
        validate: validation::validate,
        extra_receipt_sequences: |_| &[],
        extra_client_activity: |_| &[],
    };

// Shared title policy for the two existing time entities; preserve original text.
const TITLE_MAX_BYTES: usize = 1024;

pub(crate) fn valid_title(title: &str) -> bool {
    !title.trim().is_empty() && title.len() <= TITLE_MAX_BYTES && !title.contains('\0')
}

// Read-only literal search. SQLite lower() and Rust agree on ASCII folding;
// all other Unicode scalars and internal whitespace retain their exact form.
#[derive(Default)]
pub(crate) struct Search(String);

impl Search {
    pub(crate) fn new(query: Option<&str>) -> Result<Self, &'static str> {
        let query = query.unwrap_or("");
        if query.len() > 256 || query.contains('\0') {
            return Err("invalid_keyword");
        }
        Ok(Self(query.trim().to_ascii_lowercase()))
    }
    pub(crate) fn text(&self) -> &str {
        &self.0
    }
    pub(crate) fn matches(&self, values: &[&str]) -> bool {
        values
            .iter()
            .any(|value| value.to_ascii_lowercase().contains(&self.0))
    }
    pub(crate) fn event(&self, event: &events::EventData) -> bool {
        self.matches(&[
            &event.title,
            event.description.as_deref().unwrap_or(""),
            event.location.as_deref().unwrap_or(""),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_search_ascii_unicode_internal_whitespace_and_limits_are_explicit() {
        let search = Search::new(Some(" \u{3000}A  中文%_\n")).unwrap();
        assert!(search.matches(&["a  中文%_"]));
        assert!(!search.matches(&["a 中文%_"]));
        assert!(!Search::new(Some("ä")).unwrap().matches(&["Ä"]));
        assert!(Search::new(Some(&"x".repeat(256))).is_ok());
        assert!(Search::new(Some(&"界".repeat(86))).is_err());
        assert!(Search::new(Some("\0")).is_err());
        assert!(Search::new(None).unwrap().matches(&[""]));
    }
}
