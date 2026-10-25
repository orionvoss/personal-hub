//! Validate canonical business times, full history and transaction receipts.
use super::{super::error::Context, database::no_violations};
use crate::{
    core::identity::valid_id,
    modules::time::events::{Event, Mutation},
};
use rusqlite::Connection;
use serde_json::{Value, json};
fn at(c: &Connection, id: &str, version: i64) -> Result<Event, String> {
    c.query_row("SELECT event_id,version,deleted,event_data FROM sync_changes WHERE entity_type='event' AND event_id=?1 AND version=?2",
        (id,version),Event::from_row).context("event receipt is missing retained history")
}
pub(super) fn validate(c: &Connection) -> Result<(), String> {
    for sql in [
        "SELECT count(*) FROM events e LEFT JOIN sync_changes c ON c.event_id=e.id AND c.version=e.version
         WHERE c.sequence IS NULL OR c.deleted IS NOT e.deleted OR c.event_data IS NOT e.data
         OR e.version!=(SELECT max(version) FROM sync_changes WHERE event_id=e.id)",
        "SELECT count(*) FROM (SELECT event_id FROM sync_changes WHERE entity_type='event' GROUP BY event_id HAVING min(version)!=1 OR max(version)!=count(*))",
        "SELECT count(*) FROM sync_changes c JOIN events e ON e.id=c.event_id WHERE c.deleted=1 AND (c.version=1 OR c.version!=e.version)",
        "SELECT count(*) FROM sync_changes c WHERE c.entity_type='event' AND c.version>1 AND c.sequence<=
         (SELECT p.sequence FROM sync_changes p WHERE p.event_id=c.event_id AND p.version=c.version-1)",
    ] {no_violations(c,sql)?;}
    for sql in [
        "SELECT id,version,deleted,data FROM events",
        "SELECT event_id,version,deleted,event_data FROM sync_changes WHERE entity_type='event'",
    ] {
        let mut s = c
            .prepare(sql)
            .context("cannot inspect calendar snapshots")?;
        for event in s
            .query_map([], Event::from_row)
            .context("cannot read calendar snapshots")?
        {
            if !event.context("invalid calendar snapshot")?.valid() {
                return Err("invalid calendar business time or fields".to_owned());
            }
        }
    }
    let mut s=c.prepare("SELECT device_id,request_id,request_json,response_status,response_json FROM event_requests").context("cannot inspect event receipts")?;
    let mut rows = s.query([]).context("cannot read event receipts")?;
    while let Some(row) = rows.next().context("cannot read event receipt")? {
        let device: String = row.get(0).context("invalid event receipt device")?;
        let key: String = row.get(1).context("invalid event receipt key")?;
        let canonical: String = row.get(2).context("invalid event request")?;
        let status: u16 = row.get(3).context("invalid event receipt status")?;
        let encoded: String = row.get(4).context("invalid event response")?;
        let mut request: Mutation =
            serde_json::from_str(&canonical).context("invalid event request format")?;
        let response: Value =
            serde_json::from_str(&encoded).context("invalid event response format")?;
        if !valid_id(&device)
            || request.request_id != key
            || request.normalize().is_err()
            || serde_json::to_string(&request).context("cannot normalize event request")?
                != canonical
        {
            return Err("invalid event idempotency fields".to_owned());
        }
        if status == 200 {
            let sequence = response["sequence"]
                .as_i64()
                .filter(|v| *v > 0)
                .ok_or("invalid event receipt sequence")?;
            let (id,version,source):(String,i64,String)=c.query_row(
                "SELECT event_id,version,device_id FROM sync_changes WHERE entity_type='event' AND sequence=?1",
                [sequence],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).context("event receipt references another type or missing change")?;
            let prior = if request.base_version == 0 {
                None
            } else {
                Some(at(c, &request.event_id, request.base_version)?)
            };
            let expected = request
                .apply(prior.as_ref())
                .map_err(|_| "invalid event success transition")?;
            if id != request.event_id
                || source != device
                || version != expected.version
                || at(c, &id, version)? != expected
                || response != json!({"event":expected,"sequence":sequence})
            {
                return Err("event request, receipt and change disagree".to_owned());
            }
        } else if status == 409 {
            let current = response
                .get("current")
                .ok_or("event conflict missing current")?;
            let event = if current.is_null() {
                None
            } else {
                let e: Event =
                    serde_json::from_value(current.clone()).context("invalid conflict event")?;
                if e.id != request.event_id || at(c, &e.id, e.version)? != e {
                    return Err("event conflict differs from history".to_owned());
                }
                Some(e)
            };
            let code = request
                .apply(event.as_ref())
                .err()
                .filter(|c| *c != "version_exhausted")
                .ok_or("invalid cached event conflict")?;
            if response != json!({"error":code,"current":event}) {
                return Err("event conflict and request disagree".to_owned());
            }
        } else {
            return Err("unsupported event receipt status".to_owned());
        }
    }
    Ok(())
}
