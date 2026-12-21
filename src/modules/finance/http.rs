//! Finance HTTP endpoints and transactional command execution.
use super::{
    Data, Mutation, Snapshot, queries,
    rules::{self, Book},
    storage::{SqlBook, encode_snapshot, storage_data},
};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self as auth, Credential, OwnerContext, Scope},
    storage::Database,
    sync,
};
use axum::{
    Json, Router,
    extract::{
        Path, Query, RawQuery, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
    routing::{get, post},
};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::json;
use std::sync::Arc;

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .merge(super::bills::http::routes())
        .route("/finance/commands", post(mutate_handler))
        .route("/finance/entries/{id}", get(read_handler))
        .route("/finance/accounts", get(accounts_handler))
        .route("/finance/transactions", get(transactions_handler))
        .route("/finance/month", get(summary_handler))
        .route("/finance/recent", get(recent_handler))
        .route("/finance/categories", get(categories_handler))
}
async fn mutate_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Mutation>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Finance)?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(tx, device, r)
    })
    .await
}
async fn read_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Finance)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_finance_id"))?;
        queries::read(tx, &id)
    })
    .await
}
macro_rules! query_handler {
    ($name:ident,$query:ty,$action:path) => {
        async fn $name(
            State(db): State<Arc<Database>>,
            headers: HeaderMap,
            RawQuery(raw): RawQuery,
            q: Result<Query<$query>, QueryRejection>,
        ) -> Result<Reply, ApiError> {
            let credential = Credential::from_headers(&headers)?;
            auth::authorized_read(db, credential, move |tx, device| {
                sync::check_generation(&headers, &device)?;
                device.access_scope.check(Scope::Finance)?;
                crate::core::http::validate_query(raw.as_deref()).map_err(ApiError::bad_request)?;
                let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_finance_query"))?;
                $action(tx, q)
            })
            .await
        }
    };
}
query_handler!(accounts_handler, queries::Accounts, queries::accounts);
query_handler!(transactions_handler, queries::Filter, queries::transactions);
query_handler!(summary_handler, queries::Month, queries::summary);
async fn recent_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Finance)?;
        queries::recent(tx)
    })
    .await
}

async fn categories_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Finance)?;
        queries::categories(tx)
    })
    .await
}

pub(super) fn mutate(
    tx: &Transaction<'_>,
    device: OwnerContext,
    mut r: Mutation,
) -> Result<Reply, ApiError> {
    device.access_scope.check(Scope::Finance)?;
    r.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&r).map_err(|_| ApiError::internal())?;
    let cached=tx.query_row("SELECT request_json,response_status,response_json FROM finance_requests WHERE receipt_namespace=?1 AND request_id=?2",
  (&device.receipt_namespace,&r.request_id),|row|Ok((row.get::<_,String>(0)?,row.get::<_,u16>(1)?,row.get::<_,String>(2)?))).optional()?;
    if let Some((prior, status, body)) = cached {
        if prior != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    let at = crate::core::dates::utc(std::time::SystemTime::now().into());
    let reference: i64 = tx.query_row(
        "SELECT coalesce(max(sequence),0) FROM object_changes",
        [],
        |r| r.get(0),
    )?;
    let zone = crate::core::dates::hub_zone(tx)?;
    let result = rules::apply_command(&SqlBook(tx), &r, &at, zone);
    let reply = match result {
        Ok(snapshots) => {
            let mut changes = Vec::new();
            for s in snapshots {
                persist(tx, &s)?;
                let encoded = encode_snapshot(&s)?;
                tx.execute("INSERT INTO object_changes(entity_type,finance_id,version,deleted,finance_data,receipt_namespace) VALUES('finance',?1,?2,?3,?4,?5)",
    (&s.id,s.version,s.deleted,encoded,&device.receipt_namespace))?;
                changes.push((tx.last_insert_rowid(), s));
            }
            Reply::ok(success_body(&r, &changes, reference))
        }
        Err("finance_storage_error") => return Err(ApiError::internal()),
        Err(code) => Reply::conflict(
            json!({"error":code,"current":SqlBook(tx).get(&r.id).map_err(|_|ApiError::internal())?,"reference_sequence":reference}),
        ),
    };
    tx.execute("INSERT INTO finance_requests(receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence,as_of,time_zone) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
  (&device.receipt_namespace,&r.request_id,canonical,reply.status.as_u16(),reply.body.to_string(),reference,at,zone.name()))?;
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
fn persist(tx: &Transaction<'_>, s: &Snapshot) -> Result<(), ApiError> {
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
