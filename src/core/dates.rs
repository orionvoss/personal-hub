//! Strict Gregorian dates, UTC instants, and IANA timezone lookup; never uses OS local time.
use chrono::{DateTime, Datelike, NaiveDate, SecondsFormat, Utc};
use chrono_tz::Tz;

pub(crate) fn date(value: &str) -> Result<NaiveDate, &'static str> {
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| "invalid_date")?;
    if value.len() != 10 || date.year() < 1 || date.format("%Y-%m-%d").to_string() != value {
        return Err("invalid_date");
    }
    Ok(date)
}

pub(crate) fn zone(value: &str) -> Result<Tz, &'static str> {
    value.parse().map_err(|_| "unknown_time_zone")
}

pub(crate) fn hub_zone(connection: &rusqlite::Connection) -> rusqlite::Result<Tz> {
    let name: String = connection.query_row(
        "SELECT time_zone FROM hub_settings WHERE singleton=1",
        [],
        |row| row.get(0),
    )?;
    zone(&name).map_err(|_| rusqlite::Error::InvalidQuery)
}

pub(crate) fn utc(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Nanos, true)
}

pub(crate) fn instant(value: &str) -> Result<DateTime<Utc>, &'static str> {
    let local = value
        .strip_suffix('Z')
        .or_else(|| {
            let at = value.len().checked_sub(6)?;
            let offset = value.get(at..)?;
            if (offset.starts_with('+') || offset.starts_with('-'))
                && offset.as_bytes().get(3) == Some(&b':')
                && offset != "-00:00"
            {
                value.get(..at)
            } else {
                None
            }
        })
        .ok_or("invalid_instant")?;
    valid_local_shape(local)?;
    let parsed = DateTime::parse_from_rfc3339(value)
        .map_err(|_| "invalid_instant")?
        .with_timezone(&Utc);
    if !(1..=9999).contains(&parsed.year()) || parsed.timestamp_subsec_nanos() >= 1_000_000_000 {
        return Err("invalid_instant");
    }
    Ok(parsed)
}

pub(crate) fn valid_local_shape(value: &str) -> Result<(), &'static str> {
    if value.len() < 19 || value.as_bytes().get(10) != Some(&b'T') {
        return Err("invalid_local_time");
    }
    date(value.get(..10).ok_or("invalid_local_time")?)?;
    let tail = value.get(19..).ok_or("invalid_local_time")?;
    if !tail.is_empty()
        && (tail.len() < 2
            || tail.len() > 10
            || !tail.starts_with('.')
            || !tail.as_bytes()[1..].iter().all(u8::is_ascii_digit))
    {
        return Err("invalid_local_time");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super as dates;

    #[test]
    fn strict_dates_leap_days_and_rfc3339_precision_are_normalized_without_os_time() {
        for s in ["2024-02-29", "2000-02-29", "0001-01-01", "9999-12-31"] {
            assert!(dates::date(s).is_ok());
        }
        for s in [
            "2026-02-29",
            "1900-02-29",
            "2026-13-01",
            "2026-04-31",
            "2026-1-01",
            "0000-01-01",
            "2026-01-01 ",
            "bad",
            "🦀",
        ] {
            assert!(dates::date(s).is_err());
        }
        let a = dates::instant("2026-10-24T09:30:00.123456789+08:00").unwrap();
        assert_eq!(dates::utc(a), "2026-10-24T01:30:00.123456789Z");
        for s in [
            "2026-10-24T09:00:00",
            "2026-10-24T09:00:00-00:00",
            "2026-10-24T09:00:60Z",
            "2026-10-24T09:00:00.1234567891Z",
            "bad",
            "🦀🦀🦀🦀🦀Z",
        ] {
            assert!(dates::instant(s).is_err());
        }
    }
}
