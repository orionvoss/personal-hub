//! Vault HTTP handlers, transactional mutation commands, queries, and storage helpers.
use super::{
    HEADER_ID, HeaderData, ItemData, Kind, Mutation, Operation, Snapshot, validate_context,
};
use crate::core::{
    http::{ApiError, Reply, json_bytes},
    identity::{self as auth, Credential, Device, Scope, valid_id},
    storage::Database,
    sync,
};
use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
    routing::get,
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

const LIST_RESPONSE_BYTES: usize = 1024 * 1024;
// Includes a 64-byte ASCII item cursor, i64 sequence and all envelope fields.
const LIST_ENVELOPE_BYTES: usize = 256;

pub(crate) const LIST_SQL: &str = "SELECT id,kind,version,deleted,data FROM vault_objects WHERE kind='item' AND (?1 OR deleted=0) AND id>?2 COLLATE BINARY ORDER BY id COLLATE BINARY LIMIT ?3";

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/vault/status", get(status_handler))
        .route(
            "/vault/header",
            get(header_handler)
                .post(initialize_handler)
                .put(rewrap_handler),
        )
        .route("/vault/items", get(list_handler).post(create_handler))
        .route(
            "/vault/items/{id}",
            get(read_handler)
                .put(replace_handler)
                .delete(delete_handler),
        )
        .merge(sync::http::dedicated_conflict_routes(
            "/vault/conflicts",
            &[&super::SYNC_ENTITY],
            "vault_conflict_required",
        ))
        .layer(DefaultBodyLimit::max(128 * 1024))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HeaderBody {
    request_id: String,
    base_version: i64,
    data: HeaderData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    request_id: String,
    id: String,
    base_version: i64,
    data: ItemData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace {
    request_id: String,
    base_version: i64,
    data: ItemData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    request_id: String,
    base_version: i64,
}
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ListQuery {
    after: Option<String>,
    limit: Option<u16>,
    #[serde(default)]
    include_deleted: bool,
}

async fn status_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized_read(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Vault)?;
        status(tx)
    })
    .await
}
async fn header_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized_read(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Vault)?;
        header(tx)
    })
    .await
}
async fn list_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized_read(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Vault)?;
        let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
        list(tx, q)
    })
    .await
}
async fn read_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized_read(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Vault)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_vault_item_id"))?;
        item(tx, &id)
    })
    .await
}
async fn initialize_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<HeaderBody>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Vault)?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                vault_object_id: HEADER_ID.into(),
                base_version: r.base_version,
                operation: Operation::Initialize { data: r.data },
            },
        )
    })
    .await
}
async fn rewrap_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<HeaderBody>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Vault)?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                vault_object_id: HEADER_ID.into(),
                base_version: r.base_version,
                operation: Operation::Rewrap { data: r.data },
            },
        )
    })
    .await
}
async fn create_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Create>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Vault)?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        if r.base_version != 0 {
            return Err(ApiError::bad_request("invalid_vault_mutation"));
        }
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                vault_object_id: r.id,
                base_version: r.base_version,
                operation: Operation::Put { data: r.data },
            },
        )
    })
    .await
}
async fn replace_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Replace>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Vault)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_vault_item_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        if r.base_version < 1 {
            return Err(ApiError::bad_request("invalid_vault_mutation"));
        }
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                vault_object_id: id,
                base_version: r.base_version,
                operation: Operation::Put { data: r.data },
            },
        )
    })
    .await
}
async fn delete_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Delete>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Vault)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_vault_item_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                vault_object_id: id,
                base_version: r.base_version,
                operation: Operation::Delete {},
            },
        )
    })
    .await
}

pub(super) fn mutate(
    tx: &Transaction<'_>,
    device: Device,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    device.sync_scope.check(Scope::Vault)?;
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    request.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    let prior=tx.query_row("SELECT request_json,response_status,response_json FROM vault_requests WHERE device_id=?1 AND request_id=?2",(&device.device_id,&request.request_id),|r|Ok((r.get::<_,String>(0)?,r.get::<_,u16>(1)?,r.get::<_,String>(2)?))).optional()?;
    if let Some((original, status, body)) = prior {
        if original != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    let current = load(tx, &request.vault_object_id)?;
    let header = load(tx, HEADER_ID)?;
    let active: i64 = tx.query_row(
        "SELECT count(*) FROM vault_objects WHERE kind='item' AND deleted=0",
        [],
        |r| r.get(0),
    )?;
    let reference = sequence(tx)?;
    let candidate = request.apply(current.as_ref()).and_then(|candidate| {
        validate_context(&candidate, header.as_ref(), active, current.as_ref())?;
        Ok(candidate)
    });
    let reply = match candidate {
        Ok(next) => {
            let sequence = store(tx, &device.device_id, &next)?;
            Reply::ok(json!({"vault":next,"sequence":sequence}))
        }
        Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
        Err(code) => Reply::conflict(json!({"error":code,"current":current})),
    };
    crate::core::sync::conflicts::capture(
        tx,
        &device.device_id,
        &super::SYNC_ENTITY,
        &canonical,
        &reply,
    )?;
    tx.execute("INSERT INTO vault_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence) VALUES(?1,?2,?3,?4,?5,?6)",(&device.device_id,&request.request_id,canonical,reply.status.as_u16(),reply.body.to_string(),reference))?;
    Ok(reply)
}

fn status(c: &Connection) -> Result<Reply, ApiError> {
    let initialized: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM vault_objects WHERE id='vault-header')",
        [],
        |r| r.get(0),
    )?;
    let items: i64 = c.query_row(
        "SELECT count(*) FROM vault_objects WHERE kind='item' AND deleted=0",
        [],
        |r| r.get(0),
    )?;
    let conflicts: i64 = c.query_row(
        "SELECT count(*) FROM sync_conflicts WHERE entity_type='vault' AND resolved=0",
        [],
        |r| r.get(0),
    )?;
    Ok(Reply::ok(
        json!({"initialized":initialized,"item_count":items,"unresolved_conflict_count":conflicts,"lock_state":"unknown","sequence":sequence(c)?}),
    ))
}

fn header(c: &Connection) -> Result<Reply, ApiError> {
    Ok(Reply::ok(
        json!({"vault":load(c,HEADER_ID)?,"sequence":sequence(c)?}),
    ))
}

fn item(c: &Connection, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) || id == HEADER_ID {
        return Err(ApiError::bad_request("invalid_vault_item_id"));
    }
    let snapshot = load(c, id)?.ok_or_else(|| ApiError::not_found("vault_item_not_found"))?;
    Ok(Reply::ok(json!({"vault":snapshot,"sequence":sequence(c)?})))
}

fn list(c: &Connection, q: ListQuery) -> Result<Reply, ApiError> {
    let limit = q.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) || q.after.as_deref().is_some_and(|id| !valid_id(id)) {
        return Err(ApiError::bad_request("invalid_vault_query"));
    }
    let mut statement = c.prepare(LIST_SQL)?;
    let mut rows = statement.query((
        q.include_deleted,
        q.after.as_deref().unwrap_or(""),
        i64::from(limit) + 1,
    ))?;
    let mut items = Vec::new();
    let mut response_bytes = LIST_ENVELOPE_BYTES;
    let mut has_more = false;
    while let Some(row) = rows.next()? {
        if items.len() == usize::from(limit) {
            has_more = true;
            break;
        }
        let snapshot = Snapshot::from_row(row)?;
        let item_bytes = json_bytes(&snapshot)? + usize::from(!items.is_empty());
        if response_bytes + item_bytes > LIST_RESPONSE_BYTES {
            // Even a maximum legal ciphertext fits in an otherwise empty page.
            if items.is_empty() {
                return Err(ApiError::internal());
            }
            has_more = true;
            break;
        }
        response_bytes += item_bytes;
        items.push(serde_json::to_value(snapshot).map_err(|_| ApiError::internal())?);
    }
    let next = if has_more {
        items.last().and_then(|item| item["id"].as_str())
    } else {
        None
    };
    let mut body = json!({"has_more":has_more,"next_after":next,"sequence":sequence(c)?});
    body["items"] = Value::Array(items);
    Ok(Reply::ok(body))
}

impl Snapshot {
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let kind = match row.get::<_, String>(1)?.as_str() {
            "header" => Kind::Header,
            "item" => Kind::Item,
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        Ok(Self {
            id: row.get(0)?,
            kind,
            version: row.get(2)?,
            deleted: row.get(3)?,
            data: row
                .get::<_, Option<String>>(4)?
                .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                .transpose()?,
        })
    }
}
fn load(c: &Connection, id: &str) -> Result<Option<Snapshot>, ApiError> {
    Ok(c.query_row(
        "SELECT id,kind,version,deleted,data FROM vault_objects WHERE id=?1",
        [id],
        Snapshot::from_row,
    )
    .optional()?)
}
fn sequence(c: &Connection) -> Result<i64, ApiError> {
    Ok(c.query_row(
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
        [],
        |r| r.get(0),
    )?)
}
fn store(tx: &Transaction<'_>, device_id: &str, snapshot: &Snapshot) -> Result<i64, ApiError> {
    let data = snapshot
        .data
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|_| ApiError::internal())?;
    let kind = match snapshot.kind {
        Kind::Header => "header",
        Kind::Item => "item",
    };
    tx.execute("INSERT INTO vault_objects(id,kind,version,deleted,data) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET kind=excluded.kind,version=excluded.version,deleted=excluded.deleted,data=excluded.data",(&snapshot.id,kind,snapshot.version,snapshot.deleted,data))?;
    let encoded = serde_json::to_string(snapshot).map_err(|_| ApiError::internal())?;
    tx.execute("INSERT INTO sync_changes(entity_type,vault_id,version,deleted,vault_data,device_id) VALUES('vault',?1,?2,?3,?4,?5)",(&snapshot.id,snapshot.version,snapshot.deleted,encoded,device_id))?;
    Ok(tx.last_insert_rowid())
}
