//! Monotonic traffic counter delta accounting, billing cycle dates, and quota math.
//! Correctly handles reboots, agent restarts, NIC changes, counter resets, and out-of-order replays.

use chrono::{DateTime, Datelike, NaiveDate};
use chrono_tz::Tz;
use probe_core::NicCounter;
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct IntervalRates {
    pub(crate) rx_bps: f64,
    pub(crate) tx_bps: f64,
    pub(crate) interval_secs: u64,
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    next.and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(30)
}

pub(crate) fn date_in_tz(ts_secs: i64, tz: Tz) -> NaiveDate {
    DateTime::from_timestamp(ts_secs, 0)
        .map(|dt| dt.with_timezone(&tz).date_naive())
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(1970, 1, 1).unwrap())
}

/// Compute the inclusive `[cycle_start, cycle_end]` dates for a billing cycle reset day `1..=31`.
pub(crate) fn current_billing_cycle(today: NaiveDate, reset_day: u32) -> (NaiveDate, NaiveDate) {
    let rd = reset_day.clamp(1, 31);
    let this_month_day = rd.min(days_in_month(today.year(), today.month()));
    let (start_year, start_month) = if today.day() >= this_month_day {
        (today.year(), today.month())
    } else if today.month() == 1 {
        (today.year() - 1, 12)
    } else {
        (today.year(), today.month() - 1)
    };
    let start_day = rd.min(days_in_month(start_year, start_month));
    let start = NaiveDate::from_ymd_opt(start_year, start_month, start_day).unwrap();

    let (end_year, end_month) = if start_month == 12 {
        (start_year + 1, 1)
    } else {
        (start_year, start_month + 1)
    };
    let next_start_day = rd.min(days_in_month(end_year, end_month));
    let next_start = NaiveDate::from_ymd_opt(end_year, end_month, next_start_day).unwrap();
    let end = next_start.pred_opt().unwrap_or(today);
    (start, end)
}

pub(crate) fn compute_billed_bytes(rx: u64, tx: u64, mode: &str) -> u64 {
    match mode {
        "outbound" => tx,
        "inbound" => rx,
        _ => rx.saturating_add(tx),
    }
}

pub(crate) fn compute_delta(prev_boot: &str, prev_val: u64, curr_boot: &str, curr_val: u64) -> u64 {
    // Reboot: counter started from 0 after boot.
    if !prev_boot.is_empty() && !curr_boot.is_empty() && prev_boot != curr_boot {
        return curr_val;
    }
    // Same boot, counter wrapped/reset: treat new value as post-reset increment.
    if curr_val < prev_val {
        return curr_val;
    }
    curr_val - prev_val
}

/// Apply one deduplicated network counter observation for a server.
/// Out-of-order (older than stored `last_ts`) samples are ignored for forward counter state
/// so late replays never subtract or corrupt future totals.
pub(crate) fn apply_network_sample(
    tx: &Transaction<'_>,
    server_id: &str,
    ts: i64,
    boot_id: &str,
    nics: &[NicCounter],
    tz: Tz,
) -> rusqlite::Result<Option<IntervalRates>> {
    let day = date_in_tz(ts, tz).format("%Y-%m-%d").to_string();
    let mut sum_rx_delta = 0u64;
    let mut sum_tx_delta = 0u64;
    let mut max_dt = 0u64;
    let mut any_prev = false;

    for nic in nics {
        let prev = tx
            .query_row(
                "SELECT last_ts, last_rx, last_tx, boot_id FROM traffic_state WHERE server_id=?1 AND nic_name=?2",
                params![server_id, &nic.name],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)? as u64,
                        r.get::<_, i64>(2)? as u64,
                        r.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?;

        if let Some((last_ts, last_rx, last_tx, last_boot)) = prev {
            if last_ts > probe_core::unix_now_secs() {
                tx.execute("UPDATE traffic_state SET last_ts=?3,last_rx=?4,last_tx=?5,boot_id=?6 WHERE server_id=?1 AND nic_name=?2",params![server_id,nic.name,ts,nic.rx_bytes as i64,nic.tx_bytes as i64,boot_id])?;
                continue;
            }
            if ts <= last_ts {
                // Late/out-of-order replay: do not regress monotonic state or double-count.
                continue;
            }
            any_prev = true;
            let dt = (ts - last_ts) as u64;
            if dt > max_dt {
                max_dt = dt;
            }
            let rx_d = compute_delta(&last_boot, last_rx, boot_id, nic.rx_bytes);
            let tx_d = compute_delta(&last_boot, last_tx, boot_id, nic.tx_bytes);
            sum_rx_delta = sum_rx_delta.saturating_add(rx_d);
            sum_tx_delta = sum_tx_delta.saturating_add(tx_d);

            tx.execute(
                "UPDATE traffic_state SET last_ts=?3, last_rx=?4, last_tx=?5, boot_id=?6 WHERE server_id=?1 AND nic_name=?2",
                params![
                    server_id,
                    &nic.name,
                    ts,
                    nic.rx_bytes as i64,
                    nic.tx_bytes as i64,
                    boot_id
                ],
            )?;
        } else {
            // First observation of this NIC establishes baseline without fabricating past usage.
            tx.execute(
                "INSERT INTO traffic_state(server_id, nic_name, last_ts, last_rx, last_tx, boot_id)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    server_id,
                    &nic.name,
                    ts,
                    nic.rx_bytes as i64,
                    nic.tx_bytes as i64,
                    boot_id
                ],
            )?;
        }
    }

    if !any_prev {
        return Ok(None);
    }

    tx.execute(
        "INSERT INTO traffic_daily(server_id, day, rx_bytes, tx_bytes)
         VALUES(?1, ?2, ?3, ?4)
         ON CONFLICT(server_id, day) DO UPDATE SET
           rx_bytes = rx_bytes + excluded.rx_bytes,
           tx_bytes = tx_bytes + excluded.tx_bytes",
        params![server_id, &day, sum_rx_delta as i64, sum_tx_delta as i64],
    )?;

    if max_dt > 0 {
        Ok(Some(IntervalRates {
            rx_bps: sum_rx_delta as f64 / max_dt as f64,
            tx_bps: sum_tx_delta as f64 / max_dt as f64,
            interval_secs: max_dt,
        }))
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_reboot_and_counter_reset_deltas() {
        assert_eq!(compute_delta("boot1", 1000, "boot1", 1500), 500);
        // Same boot counter reset (e.g. driver reload / overflow wrap)
        assert_eq!(compute_delta("boot1", 5000, "boot1", 200), 200);
        // Reboot changed boot_id -> count post-boot bytes
        assert_eq!(compute_delta("boot1", 9000, "boot2", 350), 350);
    }

    #[test]
    fn billing_cycle_clamps_month_end_reset_day() {
        let feb = NaiveDate::from_ymd_opt(2026, 2, 20).unwrap();
        let (s, e) = current_billing_cycle(feb, 31);
        assert_eq!(s, NaiveDate::from_ymd_opt(2026, 1, 31).unwrap());
        assert_eq!(e, NaiveDate::from_ymd_opt(2026, 2, 27).unwrap());

        let mar = NaiveDate::from_ymd_opt(2026, 2, 28).unwrap();
        let (s2, e2) = current_billing_cycle(mar, 31);
        assert_eq!(s2, NaiveDate::from_ymd_opt(2026, 2, 28).unwrap());
        assert_eq!(e2, NaiveDate::from_ymd_opt(2026, 3, 30).unwrap());

        assert_eq!(compute_billed_bytes(100, 40, "outbound"), 40);
        assert_eq!(compute_billed_bytes(100, 40, "inbound"), 100);
        assert_eq!(compute_billed_bytes(100, 40, "both"), 140);
    }
}
