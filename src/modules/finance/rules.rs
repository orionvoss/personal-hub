//! Finance rules shared by transactional commands and chronological validation.
mod apply;
mod book;
mod normalize;
mod shape;

pub(super) use apply::{apply, apply_command};
pub(super) use book::{Book, balance, postings};

use crate::modules::time::dates;
pub(super) const ZONE: &str = "Asia/Hong_Kong";
pub(super) const CURRENCIES: [&str; 8] = ["CNY", "GBP", "USD", "EUR", "JPY", "HKD", "SGD", "AUD"];
pub(super) fn today(at: &str) -> Result<String, &'static str> {
    Ok(dates::instant(at)?
        .with_timezone(&chrono_tz::Asia::Hong_Kong)
        .format("%Y-%m-%d")
        .to_string())
}
fn text(s: &str, max: usize) -> bool {
    s.len() <= max && !s.contains('\0')
}
pub(super) fn business_date(s: &str, at: &str) -> Result<(), &'static str> {
    dates::date(s)?;
    if s > today(at)?.as_str() {
        return Err("future_finance_date");
    }
    Ok(())
}
fn minute(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 5
        && b[2] == b':'
        && b.iter()
            .enumerate()
            .all(|(i, b)| i == 2 || b.is_ascii_digit())
        && (b[0] - b'0') * 10 + b[1] - b'0' < 24
        && (b[3] - b'0') * 10 + b[4] - b'0' < 60
}
pub(super) fn month(s: &str) -> Result<(), &'static str> {
    dates::date(&format!("{s}-01")).map(|_| ())
}
