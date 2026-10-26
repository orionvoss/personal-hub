//! Read-only literal search. SQLite lower() and Rust agree on ASCII folding;
//! all other Unicode scalars and internal whitespace retain their exact form.
#[derive(Default)]
pub(crate) struct Search(String);

impl Search {
    pub(super) fn new(query: Option<&str>) -> Result<Self, &'static str> {
        let query = query.unwrap_or("");
        if query.len() > 256 || query.contains('\0') {
            return Err("invalid_keyword");
        }
        Ok(Self(query.trim().to_ascii_lowercase()))
    }
    pub(super) fn text(&self) -> &str {
        &self.0
    }
    pub(super) fn matches(&self, values: &[&str]) -> bool {
        values
            .iter()
            .any(|value| value.to_ascii_lowercase().contains(&self.0))
    }
    pub(super) fn event(&self, event: &super::events::EventData) -> bool {
        self.matches(&[
            &event.title,
            event.description.as_deref().unwrap_or(""),
            event.location.as_deref().unwrap_or(""),
        ])
    }
}

pub(super) fn validate_query(raw: Option<&str>) -> Result<(), &'static str> {
    let raw = raw.unwrap_or("");
    if raw.len() > 2048 {
        return Err("invalid_query");
    }
    let mut decoded = Vec::with_capacity(raw.len());
    let mut bytes = raw.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = bytes
                .next()
                .and_then(|b| (b as char).to_digit(16))
                .ok_or("invalid_query")?;
            let low = bytes
                .next()
                .and_then(|b| (b as char).to_digit(16))
                .ok_or("invalid_query")?;
            decoded.push((high * 16 + low) as u8);
        } else {
            decoded.push(byte);
        }
    }
    std::str::from_utf8(&decoded).map_err(|_| "invalid_query")?;
    Ok(())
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
    #[test]
    fn raw_query_rejects_invalid_percent_utf8_and_unbounded_input() {
        for raw in ["q=%", "q=%2", "q=%GG", "q=%FF", "q=%C3%28"] {
            assert!(validate_query(Some(raw)).is_err());
        }
        assert!(validate_query(Some("q=%E4%B8%AD%E6%96%87+ABC")).is_ok());
        assert!(validate_query(Some(&"a".repeat(2049))).is_err());
    }
}
