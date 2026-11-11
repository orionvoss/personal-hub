use super::*;

#[test]
fn reconciliation_all_concurrent_edits_are_manual_and_decisions_survive_restart_and_third_change() {
    let f = Fixture::new();
    let ah = f.add("A");
    let bh = f.add("B");
    let mut s = Server::start(&f);
    let seed = spec("event", "meeting", "seed", 0, "old");
    assert_eq!(
        call(&f, &s, &bh, &seed.0, &seed.1, Some(&seed.2)).status,
        200
    );
    let mut a = Replica::open(&f, &s, ah.clone(), "alpha");
    a.pull(&f, &s, 1);
    let op = spec("event", "meeting", "local-title", 1, "local title");
    a.queue("event", "meeting", &op.0, &op.1, op.2);
    let mut remote = event("old");
    remote["location"] = json!("另一地点");
    assert_eq!(
        call(
            &f,
            &s,
            &bh,
            "PUT",
            "/events/meeting",
            Some(&json!({"request_id":"remote-place","base_version":1,"data":remote}))
        )
        .status,
        200
    );
    a.pull(&f, &s, 1);
    assert_eq!(
        a.operation("local-title").base["data"]["location"],
        "原地点"
    );
    assert_eq!(a.send(&f, &s, "local-title", false), 409);
    let id = conflict_id(&f, &s, &ah, "local-title");
    let review = call(&f, &s, &ah, "GET", &format!("/sync/conflicts/{id}"), None);
    assert_eq!(review.body["conflict"]["base"]["data"]["title"], "old");
    assert_eq!(
        review.body["conflict"]["local"]["data"]["title"],
        "local title"
    );
    let mut chosen = remote.clone();
    chosen["title"] = json!("local title");
    let d = json!({"decision_id":"decision-one","expected_version":2,"action":"submit","confirm":true,"command":{"request_id":"decision-one","event_id":"meeting","base_version":2,"operation":{"type":"replace","data":chosen}}});
    assert_eq!(a.decide(&f, &s, &id, d).status, 200);
    remote["description"] = json!("第三端又改了描述");
    assert_eq!(
        call(
            &f,
            &s,
            &bh,
            "PUT",
            "/events/meeting",
            Some(&json!({"request_id":"third-change","base_version":2,"data":remote}))
        )
        .status,
        200
    );
    drop(a);
    s.stop();
    s = Server::start(&f);
    let mut a = Replica::open(&f, &s, ah.clone(), "alpha");
    let failed = call(
        &f,
        &s,
        &ah,
        "POST",
        &format!("/sync/conflicts/{id}/apply"),
        Some(&json!({"decision_id":"decision-one"})),
    );
    assert_eq!(failed.status, 409);
    assert_eq!(failed.body["error"], "conflict_remote_changed");
    let refreshed = call(&f, &s, &ah, "GET", &format!("/sync/conflicts/{id}"), None);
    assert_eq!(refreshed.body["conflict"]["decisions"][0]["status"], 409);
    assert_eq!(refreshed.body["conflict"]["resolved"], false);
    let mut chosen = remote;
    chosen["title"] = json!("local title");
    assert_eq!(a.decide(&f,&s,&id,json!({"decision_id":"decision-two","expected_version":3,"action":"submit","confirm":true,"command":{"request_id":"decision-two","event_id":"meeting","base_version":3,"operation":{"type":"replace","data":chosen}}})).status,200);
    let result = call(
        &f,
        &s,
        &ah,
        "POST",
        &format!("/sync/conflicts/{id}/apply"),
        Some(&json!({"decision_id":"decision-two"})),
    );
    assert_eq!(result.status, 200);
    assert_eq!(
        call(
            &f,
            &s,
            &ah,
            "POST",
            &format!("/sync/conflicts/{id}/apply"),
            Some(&json!({"decision_id":"decision-two"}))
        )
        .bytes,
        result.bytes
    );
    let normal = call(&f, &s, &bh, "GET", "/events/meeting", None);
    assert_eq!(normal.body["event"]["version"], 4);
    assert_eq!(normal.body["event"]["data"]["location"], "另一地点");
    assert_eq!(
        normal.body["event"]["data"]["description"],
        "第三端又改了描述"
    );
    assert_eq!(a.operation("local-title").body,serde_json::json!({"request_id":"local-title","base_version":1,"data":event("local title")}).to_string());
    let backup = f.directory.path().join("decisions");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    s.stop();
}
#[test]
fn reconciliation_manual_decisions_cover_each_domain_and_immutable_bill_facts() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    let wallet = spec("account", "wallet", "wallet", 0, "wallet");
    assert_eq!(
        call(&f, &s, &a, &wallet.0, &wallet.1, Some(&wallet.2)).status,
        200
    );
    for kind in [
        "todo",
        "series",
        "account",
        "transaction",
        "budget",
        "bill_plan",
    ] {
        let target = format!("{kind}-a");
        let seed = spec(kind, &target, &format!("seed-{kind}"), 0, "old");
        assert_eq!(
            call(&f, &s, &a, &seed.0, &seed.1, Some(&seed.2)).status,
            200
        );
        let remote = spec(kind, &target, &format!("remote-{kind}"), 1, "remote");
        assert_eq!(
            call(&f, &s, &b, &remote.0, &remote.1, Some(&remote.2)).status,
            200
        );
        let local = spec(kind, &target, &format!("local-{kind}"), 1, "local");
        assert_eq!(
            call(&f, &s, &a, &local.0, &local.1, Some(&local.2)).status,
            409
        );
        let id = conflict_id(&f, &s, &a, &format!("local-{kind}"));
        let review = call(&f, &s, &a, "GET", &format!("/sync/conflicts/{id}"), None);
        assert_eq!(review.body["conflict"]["base"]["version"], 1);
        assert_eq!(review.body["conflict"]["remote"]["version"], 2);
        let mut command = review.body["conflict"]["command"].clone();
        let key = format!("chosen-{kind}");
        command["request_id"] = json!(key);
        command["base_version"] = json!(2);
        let d = json!({"decision_id":key,"expected_version":2,"action":"submit","confirm":true,"command":command});
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "POST",
                &format!("/sync/conflicts/{id}/decision"),
                Some(&d)
            )
            .status,
            200
        );
        let result = call(
            &f,
            &s,
            &a,
            "POST",
            &format!("/sync/conflicts/{id}/apply"),
            Some(&json!({"decision_id":key})),
        );
        assert_eq!(result.status, 200, "{kind}");
        assert_eq!(result.body["result"][domain(kind)]["version"], 3);
    }
    let period = call(
        &f,
        &s,
        &a,
        "GET",
        "/finance/bills/bill_plan-a/periods/2024-01",
        None,
    );
    assert_eq!(period.status, 200);
    let target = period.body["period"]["id"].as_str().unwrap();
    let skip = json!({"request_id":"handled","id":target,"base_version":0,"operation":{"type":"skip_bill","plan_id":"bill_plan-a","plan_version":3,"month":"2024-01"}});
    assert_eq!(
        call(&f, &s, &b, "POST", "/finance/commands", Some(&skip)).status,
        200
    );
    let confirm = json!({"request_id":"offline-confirm","id":target,"base_version":0,"operation":{"type":"confirm_bill","plan_id":"bill_plan-a","plan_version":3,"month":"2024-01","account_version":1,"transaction":{"kind":"expense","date":"2024-01-01","minute":"12:00","from":{"endpoint":"wallet-cny","amount":"0.00000001"},"to":null,"category":"日常","note":"explicit offline candidate","included_in_budget":true}}});
    assert_eq!(
        call(&f, &s, &a, "POST", "/finance/commands", Some(&confirm)).status,
        409
    );
    let id = conflict_id(&f, &s, &a, "offline-confirm");
    let high = f.count("SELECT max(sequence) FROM sync_changes");
    assert_eq!(call(&f,&s,&a,"POST",&format!("/sync/conflicts/{id}/decision"),Some(&json!({"decision_id":"keep-fact","expected_version":1,"action":"keep_remote","confirm":true}))).status,200);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            &format!("/sync/conflicts/{id}/apply"),
            Some(&json!({"decision_id":"keep-fact"}))
        )
        .status,
        200
    );
    assert_eq!(f.count("SELECT max(sequence) FROM sync_changes"), high);
    let backup = f.directory.path().join("all-manual");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    s.stop();
}
