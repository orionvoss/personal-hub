//! Eight-decimal fixed point and persistent prefix extrema; floating point is never used.
use chrono::Datelike;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Money(pub(super) i64);
pub(super) const SCALE: i128 = 100_000_000;
impl Money {
    pub(super) fn parse(s: &str) -> Result<Self, &'static str> {
        if s.is_empty() || s.len() > 128 {
            return Err("invalid_money");
        }
        let (negative, s) = match s.as_bytes()[0] {
            b'-' => (true, &s[1..]),
            b'+' => (false, &s[1..]),
            _ => (false, s),
        };
        let mut parts = s.split('.');
        let whole = parts.next().ok_or("invalid_money")?;
        let fraction = parts.next();
        if whole.is_empty()
            || !whole.bytes().all(|b| b.is_ascii_digit())
            || parts.next().is_some()
            || fraction.is_some_and(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err("invalid_money");
        }
        let fraction = fraction.unwrap_or("").trim_end_matches('0');
        if fraction.len() > 8 {
            return Err("money_precision");
        }
        let w: i128 = whole.parse().map_err(|_| "money_overflow")?;
        let f: i128 = if fraction.is_empty() {
            0
        } else {
            fraction.parse().map_err(|_| "invalid_money")?
        };
        let n = w
            .checked_mul(SCALE)
            .and_then(|w| w.checked_add(f * 10_i128.pow(8 - fraction.len() as u32)))
            .ok_or("money_overflow")?;
        i64::try_from(if negative { -n } else { n })
            .map(Self)
            .map_err(|_| "money_overflow")
    }
}
pub(super) fn exact(n: i128) -> String {
    let sign = if n < 0 { "-" } else { "" };
    let n = n.unsigned_abs();
    let f = format!("{:08}", n % SCALE as u128)
        .trim_end_matches('0')
        .to_owned();
    format!(
        "{sign}{}{}",
        n / SCALE as u128,
        if f.is_empty() {
            String::new()
        } else {
            format!(".{f}")
        }
    )
}
pub(super) fn display(n: i128) -> String {
    let c = (n.unsigned_abs() + 500_000) / 1_000_000;
    format!(
        "{}{}.{:02}",
        if n < 0 && c > 0 { "-" } else { "" },
        c / 100,
        c % 100
    )
}
impl Serialize for Money {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&exact(i128::from(self.0)))
    }
}
impl<'de> Deserialize<'de> for Money {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

// Persistent prefix extrema. Replay edits touch O(log 3652059) nodes per date.
#[derive(Clone, Default)]
pub(super) struct Prefix(Option<Arc<Node>>);
struct Node {
    left: Prefix,
    right: Prefix,
    sum: i128,
    min: i128,
    max: i128,
}
impl Prefix {
    fn stats(&self) -> (i128, i128, i128) {
        self.0
            .as_ref()
            .map(|n| (n.sum, n.min, n.max))
            .unwrap_or_default()
    }
    pub(super) fn add(&self, date: &str, delta: i128) -> Result<Self, &'static str> {
        let day = crate::core::dates::date(date)?.num_days_from_ce();
        self.update(1, 3_652_059, day, delta)
    }
    fn update(&self, lo: i32, hi: i32, day: i32, delta: i128) -> Result<Self, &'static str> {
        if lo == hi {
            let sum = self.stats().0.checked_add(delta).ok_or("money_overflow")?;
            return Ok(Self(Some(Arc::new(Node {
                left: Self::default(),
                right: Self::default(),
                sum,
                min: sum.min(0),
                max: sum.max(0),
            }))));
        }
        let (left, right) = self
            .0
            .as_ref()
            .map(|n| (n.left.clone(), n.right.clone()))
            .unwrap_or_default();
        let mid = lo + (hi - lo) / 2;
        let (left, right) = if day <= mid {
            (left.update(lo, mid, day, delta)?, right)
        } else {
            (left, right.update(mid + 1, hi, day, delta)?)
        };
        let (a, amin, amax) = left.stats();
        let (b, bmin, bmax) = right.stats();
        let sum = a.checked_add(b).ok_or("money_overflow")?;
        let min = amin.min(a.checked_add(bmin).ok_or("money_overflow")?);
        let max = amax.max(a.checked_add(bmax).ok_or("money_overflow")?);
        Ok(Self(Some(Arc::new(Node {
            left,
            right,
            sum,
            min,
            max,
        }))))
    }
    pub(super) fn balance(&self, initial: i64) -> Result<i128, &'static str> {
        let (sum, min, max) = self.stats();
        let initial = i128::from(initial);
        for n in [min, max] {
            if i64::try_from(initial.checked_add(n).ok_or("money_overflow")?).is_err() {
                return Err("balance_overflow");
            }
        }
        initial.checked_add(sum).ok_or("money_overflow")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_boundaries_and_normalization() {
        for (input, expected) in [
            ("0.00000001", 1),
            ("-92233720368.54775808", i64::MIN),
            ("92233720368.54775807", i64::MAX),
            ("+0001.230000000", 123000000),
            ("-0", 0),
        ] {
            assert_eq!(Money::parse(input).unwrap().0, expected);
        }
        for s in [
            "92233720368.54775808",
            "-92233720368.54775809",
            "0.000000001",
            "1e2",
            "NaN",
            "1.",
            " 1",
            ".1",
        ] {
            assert!(Money::parse(s).is_err(), "{s}");
        }
        assert_eq!(exact(i128::from(i64::MAX) * 2), "184467440737.09551614");
        assert_eq!(display(800000), "0.01");
        assert_eq!(display(-500000), "-0.01");
        assert_eq!(exact(800000), "0.008");
    }

    #[test]
    fn finance_today_uses_the_business_zone_at_the_same_instant() {
        assert_eq!(
            rules::today("2026-10-27T16:01:00Z", chrono_tz::America::New_York).unwrap(),
            "2026-10-27"
        );
        use super::super::rules;
        assert_eq!(
            rules::today("2026-10-27T15:59:59.999999999Z", chrono_tz::Asia::Hong_Kong).unwrap(),
            "2026-10-27"
        );
        assert_eq!(
            rules::today("2026-10-27T16:00:00.000000000Z", chrono_tz::Asia::Hong_Kong).unwrap(),
            "2026-10-28"
        );
        assert_eq!(
            rules::today("2026-10-27T16:01:00Z", chrono_tz::Asia::Hong_Kong).unwrap(),
            "2026-10-28"
        );
        assert!(
            rules::business_date(
                "2026-10-29",
                "2026-10-27T16:01:00Z",
                chrono_tz::Asia::Hong_Kong
            )
            .is_err()
        );
        assert!(
            rules::business_date(
                "2026-10-28",
                "2026-10-27T16:01:00Z",
                chrono_tz::Asia::Hong_Kong
            )
            .is_ok()
        );
    }

    #[test]
    fn prefix_extrema_preserve_old_root_and_exact_daily_netting() {
        let base = Prefix::default()
            .add("2026-01-01", i128::from(i64::MAX))
            .unwrap()
            .add("2026-01-02", -i128::from(i64::MAX))
            .unwrap();
        assert_eq!(base.balance(0), Ok(0));
        let bad = base.add("2026-01-01", 1).unwrap();
        assert_eq!(bad.balance(0), Err("balance_overflow"));
        assert_eq!(base.balance(0), Ok(0));
        assert_eq!(bad.add("2026-01-01", -1).unwrap().balance(0), Ok(0));
        assert_eq!(
            Prefix::default()
                .add("0001-01-01", -1)
                .unwrap()
                .balance(i64::MIN),
            Err("balance_overflow")
        );
        assert_eq!(
            Prefix::default()
                .add("9999-12-31", 1)
                .unwrap()
                .balance(i64::MAX),
            Err("balance_overflow")
        );
    }
}
