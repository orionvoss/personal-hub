//! Mail object reads, bounded metadata pages and separately loaded content.
use super::{Data, Kind, Snapshot, storage};
use crate::core::{
    http::{ApiError, Reply, json_bytes},
    identity::valid_id,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{cmp::Reverse, collections::BinaryHeap};

const LIST_RESPONSE_BYTES: usize = 1024 * 1024;
// Includes an ASCII ID cursor, i64 sequence and the remaining envelope fields.
const LIST_ENVELOPE_BYTES: usize = 256;

pub(crate) const LIST_SQL: &str = "SELECT o.id,o.kind,o.version,o.deleted,o.data FROM mail_objects o LEFT JOIN mail_message_search s ON s.object_id=o.id WHERE o.kind=?1 AND o.deleted=0 AND (o.kind!='folder' OR json_extract(o.data,'$.remote_missing')=0) AND (?2 IS NULL OR json_extract(o.data,'$.account_id')=?2 OR(o.kind='account' AND o.id=?2)) AND o.id>?3 COLLATE BINARY AND (?4 IS NULL OR EXISTS(SELECT 1 FROM json_each(o.data,'$.folder_ids') WHERE value=?4)) AND (?5='' OR instr(coalesce(s.text,lower(coalesce(json_extract(o.data,'$.subject'),'')||' '||coalesce(json_extract(o.data,'$.body_text'),''))),?5)>0) AND (?6 IS NULL OR EXISTS(SELECT 1 FROM json_each(o.data,'$.local.tags') WHERE value=?6)) AND (?7 IS NULL OR json_extract(o.data,'$.local.archived')=?7) AND (?8 IS NULL OR json_extract(o.data,'$.is_read')=?8) ORDER BY o.id COLLATE BINARY LIMIT ?9";

// Read only IDs and ordering fields while selecting a page; complete summaries
// and attachment metadata are loaded for at most limit + 1 candidates afterward.
const MESSAGE_LIST_SQL: &str = "SELECT o.id,json_extract(o.data,'$.received_at'),json_extract(o.data,'$.sent_at'),coalesce(lower(json_extract(o.data,'$.from.address'))=lower(json_extract(a.data,'$.address')),0) FROM mail_objects o LEFT JOIN mail_objects a ON a.id=json_extract(o.data,'$.account_id') AND a.kind='account' AND a.deleted=0 LEFT JOIN mail_message_search s ON s.object_id=o.id WHERE o.kind='message' AND o.deleted=0 AND (?1 IS NULL OR json_extract(o.data,'$.account_id')=?1) AND (?2 IS NULL OR EXISTS(SELECT 1 FROM json_each(o.data,'$.folder_ids') WHERE value=?2)) AND (?3='' OR instr(coalesce(s.text,lower(coalesce(json_extract(o.data,'$.subject'),''))),?3)>0) AND (?4 IS NULL OR EXISTS(SELECT 1 FROM json_each(o.data,'$.local.tags') WHERE value=?4)) AND (?5 IS NULL OR json_extract(o.data,'$.local.archived')=?5) AND (?6 IS NULL OR json_extract(o.data,'$.is_read')=?6)";

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct List {
    pub(crate) account_id: Option<String>,
    pub(crate) folder_id: Option<String>,
    pub(crate) q: Option<String>,
    pub(crate) tag: Option<String>,
    pub(crate) archived: Option<bool>,
    pub(crate) is_read: Option<bool>,
    pub(crate) after: Option<String>,
    pub(crate) limit: Option<u16>,
}

pub(crate) fn read(c: &Connection, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_mail_id"));
    }
    let s = storage::load(c, id)?.ok_or_else(|| ApiError::not_found("mail_object_not_found"))?;
    Ok(Reply::ok(json!({"mail":s,"sequence":storage::high(c)?})))
}

pub(crate) fn content(c: &Connection, id: &str) -> Result<Reply, ApiError> {
    let s = storage::load(c, id)?.ok_or_else(|| ApiError::not_found("mail_object_not_found"))?;
    let Some(Data::Message(d)) = &s.data else {
        return Err(ApiError::bad_request("mail_kind_mismatch"));
    };
    let body = if let Some(r) = &d.body {
        serde_json::from_slice::<serde_json::Value>(&storage::blob(c, &r.hash)?)
            .map_err(|_| ApiError::internal())?
    } else {
        json!({"text":"","html":""})
    };
    Ok(Reply::ok(
        json!({"mail":s,"content":body,"sequence":storage::high(c)?}),
    ))
}

pub(crate) fn list(c: &Connection, kind: Kind, q: List) -> Result<Reply, ApiError> {
    if kind == Kind::Message {
        return list_messages(c, q);
    }
    let limit = q.limit.unwrap_or(25);
    if !(1..=100).contains(&limit)
        || [&q.account_id, &q.folder_id, &q.after]
            .iter()
            .any(|v| v.as_ref().is_some_and(|s| !valid_id(s)))
        || q.q.as_ref().is_some_and(|s| s.len() > 256)
        || q.tag.as_ref().is_some_and(|s| s.len() > 64)
    {
        return Err(ApiError::bad_request("invalid_mail_query"));
    }
    let kind = serde_json::to_value(kind).map_err(|_| ApiError::internal())?;
    let query = q.q.unwrap_or_default().trim().to_ascii_lowercase();
    let mut statement = c.prepare(LIST_SQL)?;
    let mut rows = statement.query(rusqlite::params![
        kind.as_str(),
        q.account_id,
        q.after.as_deref().unwrap_or(""),
        q.folder_id,
        query,
        q.tag,
        q.archived,
        q.is_read,
        i64::from(limit) + 1
    ])?;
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
        // A valid remote object's attachment metadata can itself exceed the
        // target. Return it whole as a singleton so the cursor always advances.
        if !items.is_empty() && response_bytes + item_bytes > LIST_RESPONSE_BYTES {
            has_more = true;
            break;
        }
        response_bytes += item_bytes;
        items.push(serde_json::to_value(snapshot).map_err(|_| ApiError::internal())?);
    }
    let next_after = if has_more {
        items.last().and_then(|item| item["id"].as_str())
    } else {
        None
    };
    let mut body =
        json!({"next_after":next_after,"has_more":has_more,"sequence":storage::high(c)?});
    body["items"] = Value::Array(items);
    Ok(Reply::ok(body))
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
struct Key {
    // Reverse makes newest first and None last; ID remains BINARY ascending.
    time: Reverse<Option<(i64, u32)>>,
    id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    version: u8,
    sequence: i64,
    scope: String,
    key: Key,
}

fn instant(value: Option<&str>) -> Result<Option<(i64, u32)>, ApiError> {
    value
        .map(|s| {
            chrono::DateTime::parse_from_rfc3339(s)
                .map(|t| (t.timestamp(), t.timestamp_subsec_nanos()))
                .map_err(|_| ApiError::internal())
        })
        .transpose()
}

fn scope(c: &Connection, q: &List, query: &str) -> Result<String, ApiError> {
    let generation: String = c.query_row(
        "SELECT generation FROM sync_history WHERE singleton=1",
        [],
        |r| r.get(0),
    )?;
    Ok(storage::hash_bytes(
        json!([
            generation,
            q.account_id,
            q.folder_id,
            query,
            q.tag,
            q.archived,
            q.is_read
        ])
        .to_string()
        .as_bytes(),
    ))
}

fn decode(value: &str) -> Result<Cursor, ApiError> {
    let invalid = || ApiError::bad_request("invalid_mail_cursor");
    if value.len() > 1024 {
        return Err(invalid());
    }
    let bytes = URL_SAFE_NO_PAD.decode(value).map_err(|_| invalid())?;
    let cursor: Cursor = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if cursor.version != 1
        || cursor.sequence < 0
        || !valid_id(&cursor.key.id)
        || cursor.scope.len() != 64
        || cursor
            .key
            .time
            .0
            .is_some_and(|(_, nanos)| nanos >= 2_000_000_000)
    {
        return Err(invalid());
    }
    Ok(cursor)
}

fn list_messages(c: &Connection, q: List) -> Result<Reply, ApiError> {
    let limit = q.limit.unwrap_or(25);
    if !(1..=100).contains(&limit)
        || [&q.account_id, &q.folder_id]
            .iter()
            .any(|v| v.as_ref().is_some_and(|s| !valid_id(s)))
        || q.q.as_ref().is_some_and(|s| s.len() > 256)
        || q.tag.as_ref().is_some_and(|s| s.len() > 64)
    {
        return Err(ApiError::bad_request("invalid_mail_query"));
    }
    let query =
        q.q.as_deref()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
    let scope = scope(c, &q, &query)?;
    let high = storage::high(c)?;
    let after = q.after.as_deref().map(decode).transpose()?;
    let sequence = if let Some(cursor) = &after {
        if cursor.scope != scope {
            return Err(ApiError::bad_request("invalid_mail_cursor"));
        }
        // Any message mutation may change filtering or order; an account update
        // may change whether its sender is recognized as the owner. Never append
        // pages from different views. Unrelated domain and draft writes are safe.
        let changed: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sync_changes WHERE sequence>?1 AND entity_type='mail' AND json_extract(mail_data,'$.kind') IN ('message','account'))",
            [cursor.sequence],
            |r| r.get(0),
        )?;
        if cursor.sequence > high || changed {
            return Err(ApiError::conflict("mail_list_changed"));
        }
        cursor.sequence
    } else {
        high
    };
    let mut statement = c.prepare(MESSAGE_LIST_SQL)?;
    let mut rows = statement.query(rusqlite::params![
        q.account_id,
        q.folder_id,
        query,
        q.tag,
        q.archived,
        q.is_read
    ])?;
    let mut selected = BinaryHeap::with_capacity(usize::from(limit) + 2);
    while let Some(row) = rows.next()? {
        let received: Option<String> = row.get(1)?;
        let sent: Option<String> = row.get(2)?;
        let outgoing: bool = row.get(3)?;
        let timestamp = if outgoing {
            sent.as_deref().or(received.as_deref())
        } else {
            received.as_deref().or(sent.as_deref())
        };
        let key = Key {
            time: Reverse(instant(timestamp)?),
            id: row.get(0)?,
        };
        if after.as_ref().is_some_and(|cursor| key <= cursor.key) {
            continue;
        }
        selected.push(key);
        if selected.len() > usize::from(limit) + 1 {
            selected.pop();
        }
    }
    let selected = selected.into_sorted_vec();
    let mut items = Vec::new();
    let mut response_bytes = 1024; // bounded opaque cursor plus response envelope
    let mut last = None;
    let mut has_more = false;
    for key in selected {
        if items.len() == usize::from(limit) {
            has_more = true;
            break;
        }
        let snapshot = storage::load(c, &key.id)?.ok_or_else(ApiError::internal)?;
        let bytes = json_bytes(&snapshot)? + usize::from(!items.is_empty());
        if !items.is_empty() && response_bytes + bytes > LIST_RESPONSE_BYTES {
            has_more = true;
            break;
        }
        response_bytes += bytes;
        items.push(snapshot);
        last = Some(key);
    }
    let next_after = if has_more {
        let cursor = Cursor {
            version: 1,
            sequence,
            scope,
            key: last.ok_or_else(ApiError::internal)?,
        };
        Some(URL_SAFE_NO_PAD.encode(serde_json::to_vec(&cursor).map_err(|_| ApiError::internal())?))
    } else {
        None
    };
    Ok(Reply::ok(
        json!({"items":items,"next_after":next_after,"has_more":has_more,"sequence":high}),
    ))
}

// Mail search labels retain the original account and source context.
pub(super) fn search_label(
    c: &Connection,
    kind: &str,
    d: &Value,
) -> Result<(String, String), ApiError> {
    use crate::core::search::{excerpt, join, text};
    let account = if let Some(id) = d["account_id"].as_str() {
        c.query_row(
            "SELECT json_extract(data,'$.label') FROM mail_objects WHERE id=?1 AND kind='account' AND deleted=0",
            [id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .unwrap_or_default()
    } else {
        String::new()
    };
    Ok(match kind {
        "account" => (
            text(d, "label").into(),
            join(&["邮箱", text(d, "address"), text(d, "status")]),
        ),
        "folder" => (text(d, "display_name").into(), join(&[&account, "文件夹"])),
        "message" => (
            if text(d, "subject").is_empty() {
                "(无主题)"
            } else {
                text(d, "subject")
            }
            .into(),
            join(&[
                &account,
                text(&d["from"], "address"),
                text(d, "received_at"),
                if d["remote_missing"] == true {
                    "原邮箱已缺失，本地副本保留"
                } else {
                    "邮件"
                },
            ]),
        ),
        "draft" => (
            if text(d, "subject").is_empty() {
                "(未命名草稿)"
            } else {
                text(d, "subject")
            }
            .into(),
            join(&[&account, "Hub 草稿", &excerpt(text(d, "body_text"))]),
        ),
        "operation" => (
            match text(&d["action"], "type") {
                "sync" => "同步邮箱",
                "save_draft" => "保存原邮箱草稿",
                "send" => "发送邮件",
                "set_read" => "更新已读状态",
                "move" => "移动邮件",
                _ => "删除原邮箱邮件",
            }
            .into(),
            join(&[
                &account,
                text(d, "state"),
                text(&d["frozen_draft"], "subject"),
            ]),
        ),
        _ => return Err(ApiError::internal()),
    })
}

#[cfg(test)]
mod tests {
    use super::{List, list};
    use crate::modules::mail::{Kind, Snapshot};
    use rusqlite::Connection;
    use serde_json::{Value, json};

    const PAGE_BYTES: usize = 1024 * 1024;

    fn save(c: &Connection, snapshot: &Value) {
        let typed: Snapshot = serde_json::from_value(snapshot.clone()).unwrap();
        assert!(
            typed.valid(),
            "paging fixtures must be legal mail snapshots"
        );
        c.execute(
            "INSERT INTO mail_objects(id,kind,version,deleted,data) VALUES(?1,?2,1,0,?3)",
            (
                typed.id,
                snapshot["kind"].as_str(),
                serde_json::to_string(&typed.data).unwrap(),
            ),
        )
        .unwrap();
    }

    fn page(c: &Connection, kind: Kind, after: Option<&str>) -> Value {
        list(
            c,
            kind,
            List {
                after: after.map(str::to_owned),
                limit: Some(100),
                ..List::default()
            },
        )
        .unwrap_or_else(|_| panic!("valid mail page failed"))
        .body
    }

    #[test]
    fn mail_pages_bound_escaped_drafts_and_advance_past_oversized_metadata() {
        let mut c = Connection::open_in_memory().unwrap();
        crate::core::storage::upgrade(&mut c).unwrap();
        let content = "\u{1}".repeat(64 * 1024);
        for n in 0..5 {
            save(
                &c,
                &json!({"id":format!("draft-{n}"),"kind":"draft","version":1,"deleted":false,
                "data":{"account_id":"account","mode":"new","source_message_id":null,
                    "to":[],"cc":[],"bcc":[],"subject":"Synthetic draft","body_text":content,
                    "attachments":[],"tags":[],"links":[]}}),
            );
        }
        let mut after = None;
        let mut found = Vec::new();
        let mut pages = 0;
        loop {
            let result = page(&c, Kind::Draft, after.as_deref());
            assert!(serde_json::to_vec(&result).unwrap().len() <= PAGE_BYTES);
            let items = result["items"].as_array().unwrap();
            assert_eq!(items.len(), if pages < 2 { 2 } else { 1 });
            for item in items {
                assert!(
                    item["data"]["body_text"] == content,
                    "large draft was truncated"
                );
                found.push(item["id"].as_str().unwrap().to_owned());
            }
            pages += 1;
            assert_eq!(result["sequence"], 0);
            if result["has_more"] == false {
                assert!(result["next_after"].is_null());
                break;
            }
            after = Some(result["next_after"].as_str().unwrap().to_owned());
            assert_eq!(after.as_ref(), found.last());
            assert!(pages < 3);
        }
        assert_eq!(
            found,
            (0..5).map(|n| format!("draft-{n}")).collect::<Vec<_>>()
        );

        let mut message = json!({"id":"message-a","kind":"message","version":1,"deleted":false,
            "data":{"account_id":"account","remote_id":"remote","folder_ids":[],"remote_revision":null,
                "subject":"Synthetic source","from":null,"to":[],"cc":[],"reply_to":[],
                "received_at":null,"sent_at":null,"is_read":false,"is_draft":false,"remote_missing":false,
                "body":null,"raw":null,"mime":null,"attachments":[],"content_complete":false,
                "content_error":null,"local":{"tags":[],"archived":false,"links":[]}}});
        save(&c, &message);
        message["id"] = json!("message-c");
        save(&c, &message);
        message["id"] = json!("message-b");
        message["data"]["attachments"] = Value::Array((0..100).map(|n| json!({
            "remote_id":format!("{n:03}{}","r".repeat(4093)),"name":"n".repeat(1024),
            "content_type":"c".repeat(255),"byte_length":0,"blob":null,
            "reference_url":format!("https://example.invalid/{}","r".repeat(6000)),"complete":false
        })).collect());
        assert!(serde_json::to_vec(&message).unwrap().len() > PAGE_BYTES);
        save(&c, &message);

        let first = page(&c, Kind::Message, None);
        assert_eq!(first["items"].as_array().unwrap().len(), 1);
        assert_eq!(first["items"][0]["id"], "message-a");
        assert_eq!(first["has_more"], true);
        let oversized = page(&c, Kind::Message, first["next_after"].as_str());
        assert!(serde_json::to_vec(&oversized).unwrap().len() > PAGE_BYTES);
        assert_eq!(oversized["items"].as_array().unwrap().len(), 1);
        assert!(
            oversized["items"][0] == message,
            "oversized source metadata changed"
        );
        assert_eq!(oversized["has_more"], true);
        let last = page(&c, Kind::Message, oversized["next_after"].as_str());
        assert_eq!(last["items"].as_array().unwrap().len(), 1);
        assert_eq!(last["items"][0]["id"], "message-c");
        assert_eq!(last["has_more"], false);
        assert!(last["next_after"].is_null());
        let empty = list(
            &c,
            Kind::Message,
            List {
                q: Some("not present".into()),
                ..List::default()
            },
        )
        .unwrap_or_else(|_| panic!("empty query failed"))
        .body;
        assert_eq!(
            empty,
            json!({"items":[],"has_more":false,"next_after":null,"sequence":0})
        );
    }

    fn message(id: &str, received: Option<&str>, sent: Option<&str>, outgoing: bool) -> Value {
        json!({"id":id,"kind":"message","version":1,"deleted":false,
            "data":{"account_id":"account","remote_id":id,"folder_ids":[],"remote_revision":null,
                "subject":"Synthetic ordering","from":{"name":"Synthetic","address":if outgoing {"OWNER@example.test"} else {"sender@example.test"}},"to":[],"cc":[],"reply_to":[],
                "received_at":received,"sent_at":sent,"is_read":false,"is_draft":false,"remote_missing":false,
                "body":null,"raw":null,"mime":null,"attachments":[],"content_complete":false,
                "content_error":null,"local":{"tags":["order"],"archived":false,"links":[]}}})
    }

    #[test]
    fn mail_message_pages_order_exact_instants_and_reject_changed_views() {
        let mut c = Connection::open_in_memory().unwrap();
        crate::core::storage::upgrade(&mut c).unwrap();
        save(
            &c,
            &json!({"id":"account","kind":"account","version":1,"deleted":false,"data":{
                "provider":"graph","config_id":"graph","label":"Synthetic","enabled":true,"remote_id":"owner","address":"owner@example.test","status":"ready","error":null,"last_sync_at":null
            }}),
        );
        for value in [
            message(
                "a-old",
                Some("2026-11-09T00:00:00Z"),
                Some("2026-11-12T00:00:00Z"),
                false,
            ),
            message("z-new", Some("2026-11-11T00:00:00.000000002Z"), None, false),
            message(
                "b-nano",
                Some("2026-11-11T00:00:00.000000001Z"),
                None,
                false,
            ),
            message("A-tie", Some("2026-11-11T08:00:00+08:00"), None, false),
            message("a-tie", Some("2026-11-10T19:00:00-05:00"), None, false),
            message(
                "outgoing",
                Some("2026-11-01T00:00:00Z"),
                Some("2026-11-13T00:00:00Z"),
                true,
            ),
            message("sent-fallback", None, Some("2026-11-12T00:00:00Z"), false),
            message("receive-fallback", Some("2026-11-10T00:00:00Z"), None, true),
            message("A-missing", None, None, false),
            message("a-missing", None, None, false),
        ] {
            save(&c, &value);
        }
        let mut after = None;
        let mut first_cursor = None;
        let mut ids = Vec::new();
        loop {
            let result = list(
                &c,
                Kind::Message,
                List {
                    after: after.clone(),
                    limit: Some(3),
                    tag: Some("order".into()),
                    ..List::default()
                },
            )
            .unwrap_or_else(|_| panic!("message page failed"))
            .body;
            ids.extend(
                result["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| s["id"].as_str().unwrap().to_owned()),
            );
            if result["has_more"] == false {
                break;
            }
            after = result["next_after"].as_str().map(str::to_owned);
            if first_cursor.is_none() {
                first_cursor = after.clone();
            }
            assert!(ids.len() <= 10);
        }
        assert_eq!(
            ids,
            [
                "outgoing",
                "sent-fallback",
                "z-new",
                "b-nano",
                "A-tie",
                "a-tie",
                "receive-fallback",
                "a-old",
                "A-missing",
                "a-missing"
            ]
        );
        assert!(
            list(
                &c,
                Kind::Message,
                List {
                    after: first_cursor.clone(),
                    tag: Some("different".into()),
                    ..List::default()
                }
            )
            .is_err()
        );
        assert!(
            list(
                &c,
                Kind::Message,
                List {
                    after: Some("a-old".into()),
                    ..List::default()
                }
            )
            .is_err()
        );
        assert!(
            list(
                &c,
                Kind::Message,
                List {
                    after: Some("x".repeat(1025)),
                    ..List::default()
                }
            )
            .is_err()
        );
        // New mail after page one makes continuation explicit instead of mixing
        // old and new pages (including new mail with an older source timestamp).
        c.execute(
            "INSERT INTO devices(id,token_hash) VALUES('synthetic',zeroblob(32))",
            [],
        )
        .unwrap();
        let added = message("arrived-later", Some("2026-11-02T00:00:00Z"), None, false);
        save(&c, &added);
        c.execute("INSERT INTO sync_changes(entity_type,mail_id,version,deleted,mail_data,device_id) VALUES('mail',?1,1,0,?2,'synthetic')", ("arrived-later",added.to_string())).unwrap();
        assert!(
            list(
                &c,
                Kind::Message,
                List {
                    after: first_cursor,
                    tag: Some("order".into()),
                    ..List::default()
                }
            )
            .is_err()
        );
        let refreshed = page(&c, Kind::Message, None);
        assert_eq!(refreshed["items"].as_array().unwrap().len(), 11);
    }
}
