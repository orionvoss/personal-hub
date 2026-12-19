//! Exact fixed-point billing math (scale = 10,000, zero float accumulation)
//! and multi-currency / provider / region summaries.
//! Purely informational: never writes to the finance module.

use chrono::{DateTime, NaiveDate};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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

    pub(crate) fn months(self) -> i128 {
        match self {
            Self::Monthly => 1,
            Self::Quarterly => 3,
            Self::Semiannual => 6,
            Self::Annual => 12,
            Self::Biennial => 24,
            Self::Triennial => 36,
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

/// Divide `amount * mul / div` with half-away-from-zero rounding using `i128` integers.
fn scale_div_round(amount: i128, mul: i128, div: i128) -> i64 {
    if div <= 0 {
        return 0;
    }
    let num = amount.saturating_mul(mul);
    let rounded = if num >= 0 {
        (num + div / 2) / div
    } else {
        (num - div / 2) / div
    };
    rounded.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

pub(crate) fn monthly_equivalent_scaled(amount: i64, cycle: BillingCycle) -> i64 {
    scale_div_round(amount as i128, 1, cycle.months())
}

pub(crate) fn annual_equivalent_scaled(amount: i64, cycle: BillingCycle) -> i64 {
    scale_div_round(amount as i128, 12, cycle.months())
}

pub(crate) fn validate_currency(raw: &str) -> Result<String, &'static str> {
    let up = raw.trim().to_ascii_uppercase();
    if up.len() != 3 || !up.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err("invalid_currency");
    }
    Ok(up)
}

pub(crate) fn remaining_days(expires_at: Option<&str>, now_secs: i64, tz: Tz) -> Option<i64> {
    let raw = expires_at?.trim();
    let exp = NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok()?;
    let today = DateTime::from_timestamp(now_secs, 0)?
        .with_timezone(&tz)
        .date_naive();
    Some((exp - today).num_days())
}

#[derive(Debug, Clone)]
pub(crate) struct ServerBillingRecord {
    pub(crate) provider: String,
    pub(crate) region_label: String,
    pub(crate) purchase_price_scaled: Option<i64>,
    pub(crate) renewal_price_scaled: Option<i64>,
    pub(crate) currency: String,
    pub(crate) cycle: Option<BillingCycle>,
}

#[derive(Debug, Serialize)]
pub(crate) struct CurrencyTotal {
    pub(crate) currency: String,
    pub(crate) server_count: usize,
    pub(crate) monthly_renewal: String,
    pub(crate) annual_renewal: String,
    pub(crate) monthly_purchase: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct GroupTotal {
    pub(crate) key: String,
    pub(crate) currency: String,
    pub(crate) server_count: usize,
    pub(crate) monthly_renewal: String,
    pub(crate) annual_renewal: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct BillingSummary {
    pub(crate) total_servers: usize,
    pub(crate) priced_servers: usize,
    pub(crate) by_currency: Vec<CurrencyTotal>,
    pub(crate) by_provider: Vec<GroupTotal>,
    pub(crate) by_region: Vec<GroupTotal>,
}

pub(crate) fn summarize_billing(records: &[ServerBillingRecord]) -> BillingSummary {
    #[derive(Default)]
    struct Acc {
        count: usize,
        monthly_renewal: i128,
        annual_renewal: i128,
        monthly_purchase: i128,
    }

    let mut by_curr: BTreeMap<String, Acc> = BTreeMap::new();
    let mut by_prov: BTreeMap<(String, String), Acc> = BTreeMap::new();
    let mut by_reg: BTreeMap<(String, String), Acc> = BTreeMap::new();
    let mut priced = 0usize;

    for r in records {
        let Some(cycle) = r.cycle else {
            continue;
        };
        let eff_renewal = r.renewal_price_scaled.or(r.purchase_price_scaled);
        if eff_renewal.is_none() && r.purchase_price_scaled.is_none() {
            continue;
        }
        priced += 1;
        let curr = if r.currency.is_empty() {
            "USD".to_owned()
        } else {
            r.currency.to_ascii_uppercase()
        };
        let mr = eff_renewal
            .map(|p| monthly_equivalent_scaled(p, cycle) as i128)
            .unwrap_or(0);
        let ar = eff_renewal
            .map(|p| annual_equivalent_scaled(p, cycle) as i128)
            .unwrap_or(0);
        let mp = r
            .purchase_price_scaled
            .map(|p| monthly_equivalent_scaled(p, cycle) as i128)
            .unwrap_or(0);

        let c_acc = by_curr.entry(curr.clone()).or_default();
        c_acc.count += 1;
        c_acc.monthly_renewal += mr;
        c_acc.annual_renewal += ar;
        c_acc.monthly_purchase += mp;

        let prov_key = if r.provider.trim().is_empty() {
            "未填写".to_owned()
        } else {
            r.provider.trim().to_owned()
        };
        let p_acc = by_prov.entry((prov_key, curr.clone())).or_default();
        p_acc.count += 1;
        p_acc.monthly_renewal += mr;
        p_acc.annual_renewal += ar;

        let reg_key = if r.region_label.trim().is_empty() {
            "未填写".to_owned()
        } else {
            r.region_label.trim().to_owned()
        };
        let r_acc = by_reg.entry((reg_key, curr)).or_default();
        r_acc.count += 1;
        r_acc.monthly_renewal += mr;
        r_acc.annual_renewal += ar;
    }

    BillingSummary {
        total_servers: records.len(),
        priced_servers: priced,
        by_currency: by_curr
            .into_iter()
            .map(|(currency, a)| CurrencyTotal {
                currency,
                server_count: a.count,
                monthly_renewal: format_price_scaled(a.monthly_renewal as i64),
                annual_renewal: format_price_scaled(a.annual_renewal as i64),
                monthly_purchase: format_price_scaled(a.monthly_purchase as i64),
            })
            .collect(),
        by_provider: by_prov
            .into_iter()
            .map(|((key, currency), a)| GroupTotal {
                key,
                currency,
                server_count: a.count,
                monthly_renewal: format_price_scaled(a.monthly_renewal as i64),
                annual_renewal: format_price_scaled(a.annual_renewal as i64),
            })
            .collect(),
        by_region: by_reg
            .into_iter()
            .map(|((key, currency), a)| GroupTotal {
                key,
                currency,
                server_count: a.count,
                monthly_renewal: format_price_scaled(a.monthly_renewal as i64),
                annual_renewal: format_price_scaled(a.annual_renewal as i64),
            })
            .collect(),
    }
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

        let summary = summarize_billing(&[
            ServerBillingRecord {
                provider: "DMIT".into(),
                region_label: "HK".into(),
                purchase_price_scaled: Some(parse_price_scaled("36.90").unwrap()),
                renewal_price_scaled: Some(parse_price_scaled("120.00").unwrap()),
                currency: "USD".into(),
                cycle: Some(BillingCycle::Annual),
            },
            ServerBillingRecord {
                provider: "Aliyun".into(),
                region_label: "CN".into(),
                purchase_price_scaled: Some(parse_price_scaled("99.00").unwrap()),
                renewal_price_scaled: Some(parse_price_scaled("300.00").unwrap()),
                currency: "CNY".into(),
                cycle: Some(BillingCycle::Annual),
            },
            ServerBillingRecord {
                provider: "DMIT".into(),
                region_label: "US".into(),
                purchase_price_scaled: Some(parse_price_scaled("10.00").unwrap()),
                renewal_price_scaled: Some(parse_price_scaled("10.00").unwrap()),
                currency: "USD".into(),
                cycle: Some(BillingCycle::Monthly),
            },
        ]);
        assert_eq!(summary.total_servers, 3);
        assert_eq!(summary.by_currency.len(), 2);
        let cny = summary
            .by_currency
            .iter()
            .find(|c| c.currency == "CNY")
            .unwrap();
        assert_eq!(cny.monthly_renewal, "25.00");
        assert_eq!(cny.annual_renewal, "300.00");
        let usd = summary
            .by_currency
            .iter()
            .find(|c| c.currency == "USD")
            .unwrap();
        assert_eq!(usd.monthly_renewal, "20.00");
        assert_eq!(usd.annual_renewal, "240.00");
    }
}
