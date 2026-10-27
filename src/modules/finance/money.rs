//! Eight-decimal fixed point; floating point is never used.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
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
