//! Per-period price in the original currency.
use serde::{Deserialize, Serialize};

pub(crate) const PRICE_SCALE: i64 = 10_000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BillingCycle {
    Monthly,
    Quarterly,
    Semiannual,
    Annual,
    Biennial,
    Triennial,
}

impl BillingCycle {
    pub(crate) fn from_str(raw: &str) -> Option<Self> {
        match raw {
            "monthly" => Some(Self::Monthly),
            "quarterly" => Some(Self::Quarterly),
            "semiannual" => Some(Self::Semiannual),
            "annual" => Some(Self::Annual),
            "biennial" => Some(Self::Biennial),
            "triennial" => Some(Self::Triennial),
            _ => None,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Monthly => "monthly",
            Self::Quarterly => "quarterly",
            Self::Semiannual => "semiannual",
            Self::Annual => "annual",
            Self::Biennial => "biennial",
            Self::Triennial => "triennial",
        }
    }
}

/// Parse an exact decimal price string (up to 4 fractional digits) into scaled `i64`.
pub(crate) fn parse_price_scaled(raw: &str) -> Result<i64, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err("invalid_price");
    }
    let (int_part, frac_part) = match trimmed.split_once('.') {
        Some((i, f)) => (i, f),
        None => (trimmed, ""),
    };
    if int_part.is_empty()
        || !int_part.bytes().all(|b| b.is_ascii_digit())
        || !frac_part.bytes().all(|b| b.is_ascii_digit())
        || frac_part.len() > 4
    {
        return Err("invalid_price");
    }
    let whole: i128 = int_part.parse().map_err(|_| "invalid_price")?;
    let mut frac_padded = frac_part.to_owned();
    while frac_padded.len() < 4 {
        frac_padded.push('0');
    }
    let frac: i128 = frac_padded.parse().map_err(|_| "invalid_price")?;
    let scaled = whole
        .checked_mul(PRICE_SCALE as i128)
        .and_then(|w| w.checked_add(frac))
        .ok_or("invalid_price")?;
    if scaled > i64::MAX as i128 {
        return Err("invalid_price");
    }
    Ok(scaled as i64)
}

/// Format scaled `i64` to exact decimal with 2 digits (or up to 4 when non-zero trailing digits exist).
pub(crate) fn format_price_scaled(scaled: i64) -> String {
    let sign = if scaled < 0 { "-" } else { "" };
    let abs = (scaled as i128).abs();
    let whole = abs / PRICE_SCALE as i128;
    let frac = abs % PRICE_SCALE as i128;
    if frac % 100 == 0 {
        format!("{sign}{whole}.{:02}", frac / 100)
    } else {
        let s = format!("{frac:04}");
        let trimmed = s.trim_end_matches('0');
        format!("{sign}{whole}.{trimmed}")
    }
}

pub(crate) fn validate_currency(raw: &str) -> Result<String, &'static str> {
    let up = raw.trim().to_ascii_uppercase();
    if up.len() != 3 || !up.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err("invalid_currency");
    }
    Ok(up)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_decimal_parsing_and_multi_currency_isolation() {
        let p1 = parse_price_scaled("12.00").unwrap();
        let p2 = parse_price_scaled("120.50").unwrap();
        assert_eq!(format_price_scaled(p1), "12.00");
        assert_eq!(format_price_scaled(p2), "120.50");
        assert_eq!(parse_price_scaled("0.0001").unwrap(), 1);
        assert_eq!(format_price_scaled(1), "0.0001");
        assert!(parse_price_scaled("-5").is_err());
        assert!(parse_price_scaled("1.23456").is_err());

        assert_eq!(format_price_scaled(0), "0.00");
        assert_eq!(validate_currency("usd").unwrap(), "USD");
    }
}
