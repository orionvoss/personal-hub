//! Validate canonical business times, full history and transaction receipts.
use super::{super::error::Context, database::no_violations};
use crate::{
    core::identity::valid_id,
    modules::time::recurrence::{Mutation, Series},
};
use rusqlite::Connection;
use serde_json::{Value, json};
fn at(c: &Connection, id: &str, version: i64) -> Result<Series, String> {
    c.query_row("SELECT series_id,version,deleted,series_data FROM sync_changes WHERE entity_type='series' AND series_id=?1 AND version=?2",
        (id,version),Series::from_row).context("series receipt is missing retained history")
}
pub(super) fn validate(c: &Connection, version: i32) -> Result<(), String> {
    for sql in [
        "SELECT count(*) FROM calendar_series e LEFT JOIN sync_changes c ON c.series_id=e.id AND c.version=e.version
         WHERE c.sequence IS NULL OR c.deleted IS NOT e.deleted OR c.series_data IS NOT e.data
         OR e.version!=(SELECT max(version) FROM sync_changes WHERE series_id=e.id)",
        "SELECT count(*) FROM (SELECT series_id FROM sync_changes WHERE entity_type='series' GROUP BY series_id HAVING min(version)!=1 OR max(version)!=count(*))",
        "SELECT count(*) FROM sync_changes c JOIN calendar_series e ON e.id=c.series_id WHERE c.deleted=1 AND (c.version=1 OR c.version!=e.version)",
        "SELECT count(*) FROM sync_changes c WHERE c.entity_type='series' AND c.version>1 AND c.sequence<=
         (SELECT p.sequence FROM sync_changes p WHERE p.series_id=c.series_id AND p.version=c.version-1)",
    ] {no_violations(c,sql)?;}
    for sql in [
        "SELECT id,version,deleted,data FROM calendar_series",
        "SELECT series_id,version,deleted,series_data FROM sync_changes WHERE entity_type='series'",
    ] {
        let mut s = c.prepare(sql).context("cannot inspect series snapshots")?;
        for series in s
            .query_map([], Series::from_row)
            .context("cannot read series snapshots")?
        {
            if !series.context("invalid series snapshot")?.valid() {
                return Err("invalid series rule, exception or fields".to_owned());
            }
        }
    }
    let mut s=c.prepare("SELECT device_id,request_id,request_json,response_status,response_json FROM series_requests").context("cannot inspect series receipts")?;
    let mut rows = s.query([]).context("cannot read series receipts")?;
    while let Some(row) = rows.next().context("cannot read series receipt")? {
        let device: String = row.get(0).context("invalid series receipt device")?;
        let key: String = row.get(1).context("invalid series receipt key")?;
        let canonical: String = row.get(2).context("invalid series request")?;
        let status: u16 = row.get(3).context("invalid series receipt status")?;
        let encoded: String = row.get(4).context("invalid series response")?;
        let mut request: Mutation =
            serde_json::from_str(&canonical).context("invalid series request format")?;
        if version < 10 && request.is_restore() {
            return Err("restore_instance is impossible before schema 10".to_owned());
        }
        let response: Value =
            serde_json::from_str(&encoded).context("invalid series response format")?;
        if !valid_id(&device)
            || request.request_id != key
            || request.normalize().is_err()
            || serde_json::to_string(&request).context("cannot normalize series request")?
                != canonical
        {
            return Err("invalid series idempotency fields".to_owned());
        }
        if status == 200 {
            let sequence = response["sequence"]
                .as_i64()
                .filter(|v| *v > 0)
                .ok_or("invalid series receipt sequence")?;
            let (id,version,source):(String,i64,String)=c.query_row(
                "SELECT series_id,version,device_id FROM sync_changes WHERE entity_type='series' AND sequence=?1",
                [sequence],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).context("series receipt references another type or missing change")?;
            let prior = if request.base_version == 0 {
                None
            } else {
                Some(at(c, &request.series_id, request.base_version)?)
            };
            let expected = request
                .apply(prior.as_ref())
                .map_err(|_| "invalid series success transition")?;
            if id != request.series_id
                || source != device
                || version != expected.version
                || at(c, &id, version)? != expected
                || response != json!({"series":expected,"sequence":sequence})
            {
                return Err("series request, receipt and change disagree".to_owned());
            }
        } else if status == 409 {
            let current = response
                .get("current")
                .ok_or("series conflict missing current")?;
            let series = if current.is_null() {
                None
            } else {
                let e: Series =
                    serde_json::from_value(current.clone()).context("invalid conflict series")?;
                if e.id != request.series_id || at(c, &e.id, e.version)? != e {
                    return Err("series conflict differs from history".to_owned());
                }
                Some(e)
            };
            let code = request
                .apply(series.as_ref())
                .err()
                .filter(|c| *c != "version_exhausted")
                .ok_or("invalid cached series conflict")?;
            if response != json!({"error":code,"current":series}) {
                return Err("series conflict and request disagree".to_owned());
            }
        } else {
            return Err("unsupported series receipt status".to_owned());
        }
    }
    Ok(())
}
