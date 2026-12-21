use super::super::mail::{graph_connect, operation, source_object};
use super::*;
use crate::support::mail_provider::MailProvider;

fn save(f: &Fixture, s: &Server, h: &Path, path: &str, body: Value) {
    let result = call(f, s, h, "POST", path, Some(&body));
    assert_eq!(result.status, 200, "{}", result.body);
}

#[test]
fn search_and_weak_references_read_six_authorities_without_changing_sequence() {
    let f = Fixture::new();
    let h = f.add("search-client");
    let peer = MailProvider::start();
    let mut command = f.command();
    peer.configure(&mut command);
    let mut s = Server::start_command(&f, command);
    save(
        &f,
        &s,
        &h,
        "/todos",
        json!({"request_id":"todo-create","id":"search-todo","base_version":0,"title":"zircon todo"}),
    );
    save(
        &f,
        &s,
        &h,
        "/projects",
        json!({"request_id":"project-create","id":"search-project","base_version":0,"data":{"kind":"project","title":"zircon project","description":"Independent project source","start_date":null,"end_date":null,"parent_id":null}}),
    );
    save(
        &f,
        &s,
        &h,
        "/events",
        json!({"request_id":"event-create","id":"search-event","base_version":0,"data":{"title":"zircon event","description":null,"location":"Synthetic room","time":{"type":"all_day","start_date":"2026-10-02","end_date":"2026-10-03"}}}),
    );
    save(
        &f,
        &s,
        &h,
        "/finance/commands",
        json!({"request_id":"wallet-create","id":"search-wallet","base_version":0,"operation":{"type":"put","data":{"type":"account","name":"Wallet","currencies":[{"id":"search-hkd","currency":"HKD","initial":"1","start_date":"2026-10-01"}]}}}),
    );
    save(
        &f,
        &s,
        &h,
        "/finance/commands",
        json!({"request_id":"finance-create","id":"search-finance","base_version":0,"operation":{"type":"put","data":{"type":"transaction","kind":"expense","date":"2026-10-02","minute":"12:34","from":{"endpoint":"search-hkd","amount":"0.00000001"},"to":null,"category":"zircon finance","note":"Precisely recorded synthetic expense","included_in_budget":true}}}),
    );
    save(
        &f,
        &s,
        &h,
        "/mail/accounts",
        json!({"request_id":"mail-account-create","id":"search-mailbox","base_version":0,"provider":"graph","config_id":"graph","label":"Mailbox"}),
    );
    graph_connect(&f, &s, &h, &peer, "search-mailbox", json!({}));
    peer.add_graph_message("search-mail", "zircon mail");
    let synced = operation(&f, &s, &h, "search-mail-sync", "search-mailbox");
    assert_eq!(synced["state"], "complete");
    let mail_id = source_object(&f, "search-mailbox", "search-mail");
    let material = json!({"title":"zircon material","collection":"Research","tags":[],"links":[{"kind":"todo","id":"search-todo"}],"content":"Retain weak reference after deletion","url":null,"file":null});
    save(
        &f,
        &s,
        &h,
        "/materials/commands",
        json!({"request_id":"material-create","material_id":"search-material","base_version":0,"operation":{"type":"create","kind":"note","data":material}}),
    );
    let before = f.count("SELECT max(sequence) FROM object_changes");
    assert_eq!(
        request(&f, &s.address, None, "GET", "/search?q=zircon", None).status,
        401
    );
    assert_eq!(
        request(
            &f,
            &s.address,
            None,
            "GET",
            "/references?kind=todo&id=search-todo",
            None
        )
        .status,
        401
    );
    let response = call(&f, &s, &h, "GET", "/search?q=ZiRcOn", None);
    assert_eq!(response.status, 200, "{}", response.body);
    let items = response.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 6);
    assert_eq!(response.body["sequence"], before);
    assert_eq!(response.body["has_more"], false);
    let expected = [
        ("event", "/calendar?open=event&id=search-event"),
        ("finance", "/finance?open=entry&id=search-finance"),
        ("mail", &format!("/mail?open=object&id={mail_id}")),
        ("material", "/materials?open=entry&id=search-material"),
        ("project", "/calendar?open=project&id=search-project"),
        ("todo", "/calendar?open=todo&id=search-todo"),
    ];
    for (item, (kind, href)) in items.iter().zip(expected) {
        assert_eq!(item["kind"], kind);
        let id = if kind == "mail" {
            mail_id.clone()
        } else {
            format!("search-{kind}")
        };
        assert_eq!(item["id"], id);
        assert_eq!(item["href"], href);
        assert!(item["title"].as_str().unwrap().contains("zircon"));
        let reference = call(
            &f,
            &s,
            &h,
            "GET",
            &format!("/references?kind={kind}&id={id}"),
            None,
        );
        assert_eq!(reference.status, 200);
        assert_eq!(&reference.body["item"], item);
        assert_eq!(reference.body["sequence"], before);
    }
    assert!(
        items[1]["detail"]
            .as_str()
            .unwrap()
            .contains("0.00000001 HKD")
    );
    let bounded = call(&f, &s, &h, "GET", "/search?q=zircon&limit=2", None);
    assert_eq!(bounded.body["items"].as_array().unwrap().len(), 2);
    assert_eq!(bounded.body["has_more"], true);
    let picker = call(&f, &s, &h, "GET", "/search?kind=material", None);
    assert_eq!(picker.status, 200);
    assert_eq!(picker.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(call(&f, &s, &h, "GET", "/search", None).status, 400);
    assert_eq!(f.count("SELECT max(sequence) FROM object_changes"), before);
    let removed = call(
        &f,
        &s,
        &h,
        "DELETE",
        "/todos/search-todo",
        Some(&json!({"request_id":"todo-delete","base_version":1})),
    );
    assert_eq!(removed.status, 200, "{}", removed.body);
    let after = f.count("SELECT max(sequence) FROM object_changes");
    assert_eq!(after, before + 1);
    let reference = call(
        &f,
        &s,
        &h,
        "GET",
        "/references?kind=todo&id=search-todo",
        None,
    );
    assert_eq!(reference.body["item"], Value::Null);
    assert_eq!(reference.body["sequence"], after);
    assert_eq!(
        call(&f, &s, &h, "GET", "/references?kind=todo&id=absent", None).body["item"],
        Value::Null
    );
    let retained = call(
        &f,
        &s,
        &h,
        "GET",
        "/materials/entries/search-material",
        None,
    );
    assert_eq!(
        retained.body["material"]["data"]["links"],
        json!([{"kind":"todo","id":"search-todo"}])
    );
    assert_eq!(f.count("SELECT max(sequence) FROM object_changes"), after);
    s.stop();
    peer.assert_clean();
}

#[test]
fn global_search_balances_quota_across_modules_without_wasting_slots() {
    let f = Fixture::new();
    let h = f.add("search-fair-client");
    let mut s = Server::start(&f);
    for i in 0..8 {
        save(
            &f,
            &s,
            &h,
            "/events",
            json!({
                "request_id": format!("quartz-event-{i}"),
                "id": format!("quartz-event-{i}"),
                "base_version": 0,
                "data": {
                    "title": format!("quartz event {i}"),
                    "description": null,
                    "location": "Room",
                    "time": {"type": "all_day", "start_date": "2026-10-02", "end_date": "2026-10-03"}
                }
            }),
        );
    }
    for i in 0..2 {
        save(
            &f,
            &s,
            &h,
            "/todos",
            json!({
                "request_id": format!("quartz-todo-{i}"),
                "id": format!("quartz-todo-{i}"),
                "base_version": 0,
                "title": format!("quartz todo {i}")
            }),
        );
    }

    let balanced = call(&f, &s, &h, "GET", "/search?q=quartz&limit=5", None);
    assert_eq!(balanced.status, 200, "{}", balanced.body);
    assert_eq!(balanced.body["has_more"], true);
    let items = balanced.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 5);
    assert_eq!(
        items
            .iter()
            .map(|v| v["kind"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["event", "event", "event", "todo", "todo"]
    );

    let single_kind = call(
        &f,
        &s,
        &h,
        "GET",
        "/search?q=quartz&kind=event&limit=5",
        None,
    );
    assert_eq!(single_kind.status, 200, "{}", single_kind.body);
    assert_eq!(single_kind.body["has_more"], true);
    let event_items = single_kind.body["items"].as_array().unwrap();
    assert_eq!(event_items.len(), 5);
    assert!(event_items.iter().all(|v| v["kind"] == "event"));

    for i in 0..8 {
        save(
            &f,
            &s,
            &h,
            "/todos",
            json!({
                "request_id": format!("obsidian-todo-{i}"),
                "id": format!("obsidian-todo-{i}"),
                "base_version": 0,
                "title": format!("obsidian todo {i}")
            }),
        );
    }
    let capped = call(&f, &s, &h, "GET", "/search?q=obsidian&limit=5", None);
    assert_eq!(capped.status, 200, "{}", capped.body);
    assert_eq!(capped.body["has_more"], true);
    let capped_items = capped.body["items"].as_array().unwrap();
    assert_eq!(capped_items.len(), 5);
    assert!(capped_items.iter().all(|v| v["kind"] == "todo"));

    let full = call(&f, &s, &h, "GET", "/search?q=obsidian&limit=10", None);
    assert_eq!(full.status, 200, "{}", full.body);
    assert_eq!(full.body["has_more"], false);
    let full_items = full.body["items"].as_array().unwrap();
    assert_eq!(full_items.len(), 8);
    assert!(full_items.iter().all(|v| v["kind"] == "todo"));

    s.stop();
}
