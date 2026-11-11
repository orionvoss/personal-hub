//! Receipt replay at each recorded reference sequence and as-of timestamp.
use super::{error, projections, replay::Replay};
use crate::{
    core::identity::valid_id,
    modules::{
        finance::{
            model::Mutation,
            queries,
            rules::{self, Book},
            storage,
        },
        time::dates,
    },
};
use rusqlite::Connection;
use serde_json::{Value, json};
pub(crate) fn validate(c: &Connection) -> Result<(), String> {
    let high = queries::high(c).map_err(|_| "cannot read finance high watermark")?;
    let schema: i32 = c
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(error)?;
    let mut replay = Replay {
        schema,
        ..Replay::default()
    };
    let mut history=c.prepare("SELECT sequence,finance_data FROM sync_changes WHERE entity_type='finance' ORDER BY sequence").map_err(error)?;
    let mut rows = history.query([]).map_err(error)?;
    let mut next = rows
        .next()
        .map_err(error)?
        .map(|r| Ok::<_, rusqlite::Error>((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .transpose()
        .map_err(error)?;
    let mut receipts=c.prepare("SELECT device_id,request_id,request_json,response_status,response_json,reference_sequence,as_of FROM finance_requests ORDER BY reference_sequence,device_id,request_id").map_err(error)?;
    let mut receipts = receipts.query([]).map_err(error)?;
    while let Some(row) = receipts.next().map_err(error)? {
        let device: String = row.get(0).map_err(error)?;
        let key: String = row.get(1).map_err(error)?;
        let encoded: String = row.get(2).map_err(error)?;
        let status: u16 = row.get(3).map_err(error)?;
        let response: String = row.get(4).map_err(error)?;
        let reference: i64 = row.get(5).map_err(error)?;
        let at: String = row.get(6).map_err(error)?;
        if reference < 0
            || reference > high
            || !valid_id(&device)
            || dates::instant(&at).map(dates::utc).as_ref() != Ok(&at)
        {
            return Err("invalid finance receipt reference".into());
        }
        while next.as_ref().is_some_and(|(seq, _)| *seq <= reference) {
            let (_, data) = next.take().unwrap();
            let s = storage::decode_snapshot(&data).map_err(error)?;
            if storage::encode_snapshot(&s).map_err(error)? != data {
                return Err("noncanonical finance history".into());
            }
            replay.advance(s)?;
            next = rows
                .next()
                .map_err(error)?
                .map(|r| Ok::<_, rusqlite::Error>((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .transpose()
                .map_err(error)?;
        }
        let mut request: Mutation = serde_json::from_str(&encoded).map_err(error)?;
        request.normalize().map_err(error)?;
        if schema < 12 && request.operation.is_bill() {
            return Err("bill operation in an older schema".into());
        }
        if request.request_id != key || serde_json::to_string(&request).map_err(error)? != encoded {
            return Err("noncanonical finance request".into());
        }
        let response: Value = serde_json::from_str(&response).map_err(error)?;
        let result = rules::apply_command(&replay, &request, &at);
        let expected = match result {
            Ok(snapshots) => {
                if status != 200 {
                    return Err("finance success has conflict status".into());
                }
                let mut changes = Vec::new();
                for (index, s) in snapshots.into_iter().enumerate() {
                    let(seq,data,source,version,deleted,id):(i64,String,String,i64,bool,String)=c.query_row(
     "SELECT sequence,finance_data,device_id,version,deleted,finance_id FROM sync_changes WHERE sequence=?1 AND entity_type='finance'",
     [reference+index as i64+1],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).map_err(error)?;
                    if source != device
                        || version != s.version
                        || deleted != s.deleted
                        || id != s.id
                        || data != storage::encode_snapshot(&s).map_err(error)?
                    {
                        return Err("finance receipt disagrees with history".into());
                    }
                    changes.push((seq, s));
                }
                crate::modules::finance::commands::success_body(&request, &changes, reference)
            }
            Err(code) => {
                if status != 409 || code == "finance_storage_error" {
                    return Err("invalid finance conflict".into());
                }
                json!({"error":code,"current":replay.get(&request.id)?,"reference_sequence":reference})
            }
        };
        if response != expected {
            return Err("finance request and receipt disagree".into());
        }
    }
    // All histories must have one success receipt (the core coverage pass enforces uniqueness).
    while let Some((_, data)) = next.take() {
        let s = storage::decode_snapshot(&data).map_err(error)?;
        if storage::encode_snapshot(&s).map_err(error)? != data {
            return Err("noncanonical finance history".into());
        }
        replay.advance(s)?;
        next = rows
            .next()
            .map_err(error)?
            .map(|r| Ok::<_, rusqlite::Error>((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .transpose()
            .map_err(error)?;
    }
    projections::validate(c, &replay)
}
