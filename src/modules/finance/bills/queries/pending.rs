//! Select lightweight unprocessed periods before loading their full page projections.
use super::*;
use std::collections::BinaryHeap;

// Period IDs are unique; month/plan only break ties between identical identities.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Candidate {
    pub date: String,
    pub id: String,
    pub month: String,
    pub plan: usize,
}

pub(super) struct Selection {
    pub plans: Vec<Snapshot>,
    pub candidates: Vec<Candidate>,
    pub examined: usize,
}

pub(super) fn select(
    c: &Connection,
    q: &Periods,
    start: &str,
    end: &str,
) -> Result<Selection, ApiError> {
    let plans = if let Some(id) = &q.plan_id {
        get(c, id)?
            .into_iter()
            .filter(|s| s.kind == "bill_plan" && !s.deleted)
            .collect::<Vec<_>>()
    } else {
        let mut stmt=c.prepare(&format!("SELECT {COLUMNS} FROM finance_entries WHERE kind='bill_plan' AND deleted=0 ORDER BY id LIMIT 1001"))?;
        stmt.query_map([], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    if plans.len() > 1000 {
        return Err(ApiError::bad_request("bill_query_limit"));
    }
    let mut candidates = BinaryHeap::with_capacity(q.limit + 2);
    let mut examined = 0;
    for (index, s) in plans.iter().enumerate() {
        let Some(Data::BillPlan { plan }) = &s.data else {
            return Err(ApiError::internal());
        };
        let lower = start.max(q.after_date.as_str());
        let mut n = month_number(&lower[..7]).map_err(ApiError::bad_request)?;
        let mut found = 0;
        while let Some((month, date, _)) = plan.next(n) {
            if date.as_str() > end {
                break;
            }
            n = month + 1;
            examined += 1;
            if examined > 100000 {
                return Err(ApiError::bad_request("bill_query_limit"));
            }
            let month = month_string(month).unwrap();
            let id = period_id(&s.id, &month);
            if date.as_str() < start
                || (date.as_str(), id.as_str()) <= (q.after_date.as_str(), q.after_id.as_str())
                || get(c, &id)?.is_some()
            {
                continue;
            }
            candidates.push(Candidate {
                date,
                id,
                month,
                plan: index,
            });
            if candidates.len() > q.limit + 1 {
                let _ = candidates.pop();
            }
            found += 1;
            if found > q.limit {
                break;
            }
        }
    }
    Ok(Selection {
        plans,
        candidates: candidates.into_sorted_vec(),
        examined,
    })
}
