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
