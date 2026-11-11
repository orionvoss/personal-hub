use super::{
    model::*,
    rules::{self, Book},
    storage::{SqlBook, encode_snapshot, storage_data},
};
use crate::core::{
    http::{ApiError, Reply},
    identity::Device,
};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::json;
pub(super) fn mutate(
    tx: &Transaction<'_>,
    device: Device,
    mut r: Mutation,
) -> Result<Reply, ApiError> {
    device.sync_scope.check_entity("finance")?;
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    r.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&r).map_err(|_| ApiError::internal())?;
    let cached=tx.query_row("SELECT request_json,response_status,response_json FROM finance_requests WHERE device_id=?1 AND request_id=?2",
  (&device.device_id,&r.request_id),|row|Ok((row.get::<_,String>(0)?,row.get::<_,u16>(1)?,row.get::<_,String>(2)?))).optional()?;
    if let Some((prior, status, body)) = cached {
        if prior != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    let at = crate::modules::time::dates::utc(std::time::SystemTime::now().into());
    let reference: i64 = tx.query_row(
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
        [],
        |r| r.get(0),
    )?;
    let result = rules::apply_command(&SqlBook(tx), &r, &at);
    let reply = match result {
        Ok(snapshots) => {
            let mut changes = Vec::new();
            for s in snapshots {
                persist(tx, &s)?;
                let encoded = encode_snapshot(&s)?;
                tx.execute("INSERT INTO sync_changes(entity_type,finance_id,version,deleted,finance_data,device_id) VALUES('finance',?1,?2,?3,?4,?5)",
    (&s.id,s.version,s.deleted,encoded,&device.device_id))?;
                changes.push((tx.last_insert_rowid(), s));
            }
            Reply::ok(success_body(&r, &changes, reference))
        }
        Err("finance_storage_error") => return Err(ApiError::internal()),
        Err(code) => Reply::conflict(
            json!({"error":code,"current":SqlBook(tx).get(&r.id).map_err(|_|ApiError::internal())?,"reference_sequence":reference}),
        ),
    };
    crate::core::sync::conflicts::capture(tx, &device.device_id, "finance", &canonical, &reply)?;
    tx.execute("INSERT INTO finance_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence,as_of) VALUES(?1,?2,?3,?4,?5,?6,?7)",
  (&device.device_id,&r.request_id,canonical,reply.status.as_u16(),reply.body.to_string(),reference,at))?;
    Ok(reply)
}
pub(super) fn success_body(
    r: &Mutation,
    changes: &[(i64, Snapshot)],
    reference: i64,
) -> serde_json::Value {
    let target = changes.iter().find(|(_, s)| s.id == r.id).map(|(_, s)| s);
    let mut body = if changes.is_empty() {
        json!({"finance":null,"sequence":null,"unchanged":true,"reference_sequence":reference})
    } else {
        json!({"finance":target,"sequence":changes.last().unwrap().0,"reference_sequence":reference})
    };
    if r.operation.is_bill() {
        body["changes"] = json!(
            changes
                .iter()
                .map(|(sequence, finance)| json!({"sequence":sequence,"finance":finance}))
                .collect::<Vec<_>>()
        );
    }
    body
}
pub(super) fn persist(tx: &Transaction<'_>, s: &Snapshot) -> Result<(), ApiError> {
    let data = s.data.as_ref().map(storage_data).transpose()?;
    tx.execute("INSERT INTO finance_entries(id,kind,version,deleted,data,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET version=excluded.version,deleted=excluded.deleted,data=excluded.data,updated_at=excluded.updated_at",
 (&s.id,&s.kind,s.version,s.deleted,data,&s.created_at,&s.updated_at))?;
    if let Some(Data::Account { currencies, .. }) = &s.data {
        for c in currencies {
            tx.execute("INSERT INTO finance_endpoints(id,account_id,currency) VALUES(?1,?2,?3) ON CONFLICT(id) DO NOTHING",(&c.id,&s.id,&c.currency))?;
        }
    }
    if s.kind == "transaction" {
        tx.execute(
            "DELETE FROM finance_postings WHERE transaction_id=?1",
            [&s.id],
        )?;
        if let Some(t) = s.transaction() {
            for (id, date, delta) in rules::postings(t) {
                tx.execute("INSERT INTO finance_postings(transaction_id,endpoint_id,date,delta) VALUES(?1,?2,?3,?4)",(&s.id,id,date,i64::try_from(delta).map_err(|_|ApiError::internal())?))?;
            }
        }
    }
    Ok(())
}
