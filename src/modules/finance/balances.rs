//! Persistent prefix extrema. Replay edits touch O(log 3652059) nodes per date.
use chrono::Datelike;
use std::sync::Arc;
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
        let day = crate::modules::time::dates::date(date)?.num_days_from_ce();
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
