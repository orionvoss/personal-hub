use super::*;
fn event(title: &str) -> Value {
    json!({"title":title,"description":"共同描述\n","location":"原地点","time":{"type":"all_day","start_date":"2024-01-01","end_date":"2024-01-02"}})
}
fn terms(name: &str) -> Value {
    json!({"name":name,"day":1,"kind":"expense","currency":"CNY","endpoint":"wallet-cny","amount":"1.00000001","category":"日常","note":name,"included_in_budget":true})
}
fn spec(kind: &str, id: &str, key: &str, version: i64, text: &str) -> (String, String, Value) {
    let create = version == 0;
    let (method, path, body) = match kind {
        "record" => ("POST", "/sync/push".into(), put(key, id, version, text)),
        "todo" => {
            if create {
                (
                    "POST",
                    "/todos".into(),
                    json!({"request_id":key,"id":id,"title":text}),
                )
            } else {
                (
                    "PUT",
                    format!("/todos/{id}/details"),
                    json!({"request_id":key,"base_version":version,"title":text,"completed":false,"deadline":null,"plan":null}),
                )
            }
        }
        "event" => {
            if create {
                (
                    "POST",
                    "/events".into(),
                    json!({"request_id":key,"id":id,"data":event(text)}),
                )
            } else {
                (
                    "PUT",
                    format!("/events/{id}"),
                    json!({"request_id":key,"base_version":version,"data":event(text)}),
                )
            }
        }
        "series" => {
            let rule = json!({"frequency":"monthly","interval":1,"weekdays":[],"ending":{"type":"count","count":4}});
            if create {
                (
                    "POST",
                    "/event-series".into(),
                    json!({"request_id":key,"id":id,"data":event(text),"rule":rule}),
                )
            } else {
                (
                    "PUT",
                    format!("/event-series/{id}"),
                    json!({"request_id":key,"base_version":version,"data":event(text),"rule":rule}),
                )
            }
        }
        _ => {
            let operation = match kind {
                "account" => {
                    json!({"type":"put","data":{"type":"account","name":text,"currencies":[{"id":format!("{id}-cny"),"currency":"CNY","initial":"0","start_date":"2024-01-01"}]}})
                }
                "transaction" => {
                    json!({"type":"put","data":{"type":"transaction","kind":"income","date":"2024-01-01","minute":"12:00","from":null,"to":{"endpoint":"wallet-cny","amount":"0.00000001"},"category":"日常","note":text,"included_in_budget":true}})
                }
                "budget" => {
                    let month = match id.chars().last().unwrap() {
                        'a' => "2024-01",
                        'b' => "2024-02",
                        'c' => "2024-03",
                        _ => "2024-04",
                    };
                    json!({"type":"put","data":{"type":"budget","month":month,"currency":"CNY","limit":if text=="old"{"1.00000001"}else{"2.00000002"}}})
                }
                "bill_plan" => {
                    if create {
                        json!({"type":"create_bill","start_month":"2024-01","terms":terms(text),"end_date":null})
                    } else {
                        json!({"type":"edit_bill","terms":terms(text),"end_date":null})
                    }
                }
                _ => panic!("unknown fixture kind"),
            };
            (
                "POST",
                "/finance/commands".into(),
                json!({"request_id":key,"id":id,"base_version":version,"operation":operation}),
            )
        }
    };
    let mut body = body;
    body["base_version"] = json!(version);
    (method.into(), path, body)
}
fn domain(kind: &str) -> &str {
    if matches!(kind, "account" | "transaction" | "budget" | "bill_plan") {
        "finance"
    } else {
        kind
    }
}
fn conflict_id(f: &Fixture, s: &Server, h: &Path, request: &str) -> String {
    let mut after = String::new();
    loop {
        let r = call(
            f,
            s,
            h,
            "GET",
            &format!("/sync/conflicts?include_resolved=true&after={after}"),
            None,
        );
        assert_eq!(r.status, 200);
        for c in r.body["conflicts"].as_array().unwrap() {
            if c["request_id"] == request {
                return c["id"].as_str().unwrap().into();
            }
        }
        assert_eq!(r.body["has_more"], true, "missing durable conflict");
        after = r.body["next_after"].as_str().unwrap().into();
    }
}
#[test]
fn reconciliation_two_durable_offline_online_replicas_keep_all_independent_deltas_and_all_types() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut s = Server::start(&f);
    let al = key_login(&f, &s, &key, None, true);
    let ah = program_header(&f, &al);
    let bl = key_login(&f, &s, &key, None, true);
    let bh = program_header(&f, &bl);
    let wallet = spec("account", "wallet", "wallet", 0, "wallet");
    assert_eq!(
        call(&f, &s, &bh, &wallet.0, &wallet.1, Some(&wallet.2)).status,
        200
    );
    let kinds = [
        "record",
        "todo",
        "event",
        "series",
        "account",
        "transaction",
        "budget",
        "bill_plan",
    ];
    for kind in kinds {
        for suffix in ["a", "b"] {
            let id = format!("{kind}-{suffix}");
            let op = spec(kind, &id, &format!("seed-{id}"), 0, "old");
            assert_eq!(
                call(&f, &s, &bh, &op.0, &op.1, Some(&op.2)).status,
                200,
                "seed {kind}"
            );
        }
    }
    let mut a = Replica::open(&f, &s, ah.clone(), "alpha");
    let mut b = Replica::open(&f, &s, bh.clone(), "beta");
    a.pull(&f, &s, 1);
    b.pull(&f, &s, 1);
    for kind in kinds {
        for (suffix, v) in [("a", 1), ("c", 0)] {
            let id = format!("{kind}-{suffix}");
            let key = format!("alpha-{id}");
            let op = spec(kind, &id, &key, v, "alpha");
            a.queue(domain(kind), &id, &op.0, &op.1, op.2);
        }
        for (suffix, v) in [("b", 1), ("d", 0)] {
            let id = format!("{kind}-{suffix}");
            let key = format!("beta-{id}");
            let op = spec(kind, &id, &key, v, "beta");
            b.queue(domain(kind), &id, &op.0, &op.1, op.2);
            assert_eq!(b.send(&f, &s, &key, false), 200, "online {kind}");
        }
    }
    drop(a);
    let mut a = Replica::open(&f, &s, ah.clone(), "alpha");
    a.pull(&f, &s, 1); // remote pull must not replace local C or saved edit bases
    for kind in kinds {
        let key = format!("alpha-{kind}-a");
        assert_eq!(a.operation(&key).base["version"], 1);
        assert!(a.operation(&key).outcome.is_none());
        for suffix in ["a", "c"] {
            let key = format!("alpha-{kind}-{suffix}");
            assert_eq!(a.send(&f, &s, &key, false), 200, "offline {kind}");
        }
    }
    // Independent permanent handling facts are also preserved, never edited.
    let bill = "bill_plan-a";
    for (month, h) in [("2024-01", &ah), ("2024-02", &bh)] {
        let p = call(
            &f,
            &s,
            h,
            "GET",
            &format!("/finance/bills/{bill}/periods/{month}"),
            None,
        );
        assert_eq!(p.status, 200);
        let cmd = json!({"request_id":format!("handle-{month}"),"id":p.body["period"]["id"],"base_version":0,"operation":{"type":"skip_bill","plan_id":bill,"plan_version":2,"month":month}});
        assert_eq!(
            call(&f, &s, h, "POST", "/finance/commands", Some(&cmd)).status,
            200
        );
    }
    a.pull(&f, &s, 1);
    b.pull(&f, &s, 1);
    for kind in kinds {
        for suffix in ["a", "b", "c", "d"] {
            let id = format!("{kind}-{suffix}");
            assert_eq!(a.item(domain(kind), &id), b.item(domain(kind), &id));
            assert_eq!(a.item(domain(kind), &id)["deleted"], false);
        }
    }
    let high = f.count("SELECT max(sequence) FROM sync_changes");
    let original = a.operation("alpha-transaction-c").clone();
    assert_eq!(
        request_text_generation(
            &f,
            &s.address,
            Some(&ah),
            &original.method,
            &original.path,
            Some(&original.body),
            Some(&original.generation)
        )
        .status,
        200
    );
    assert_eq!(f.count("SELECT max(sequence) FROM sync_changes"), high);
    assert_eq!(f.count("SELECT count(*) FROM sync_conflicts"), 0);
    let backup = f.directory.path().join("all-deltas");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    s.stop();
}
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
fn reconciliation_text_appends_true_conflict_delete_edit_and_missing_base_never_choose_a_winner() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(
        push(&f, &s, &a, &put("seed", "note", 0, "共同文本\n")).status,
        200
    );
    assert_eq!(
        push(
            &f,
            &s,
            &b,
            &put("remote-append", "note", 1, "共同文本\n远端追加\n")
        )
        .status,
        200
    );
    assert_eq!(
        push(
            &f,
            &s,
            &a,
            &put("local-append", "note", 1, "共同文本\n本地追加\n")
        )
        .status,
        409
    );
    let id = conflict_id(&f, &s, &a, "local-append");
    let c = call(&f, &s, &a, "GET", &format!("/sync/conflicts/{id}"), None);
    assert_eq!(
        c.body["conflict"]["local"]["content"],
        "共同文本\n本地追加\n"
    );
    assert_eq!(
        c.body["conflict"]["remote"]["content"],
        "共同文本\n远端追加\n"
    );
    assert_eq!(
        f.count("SELECT version FROM sync_records WHERE id='note'"),
        2
    );
    assert_eq!(push(&f, &s, &b, &delete("delete", "note", 2)).status, 200);
    assert_eq!(
        push(
            &f,
            &s,
            &a,
            &put("offline-edit", "note", 2, "保留这段离线内容")
        )
        .status,
        409
    );
    let id = conflict_id(&f, &s, &a, "offline-edit");
    let decision = json!({"decision_id":"new-record","expected_version":3,"action":"recreate","confirm":true,"command":put("new-record","retained-note",0,"保留这段离线内容")});
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            &format!("/sync/conflicts/{id}/decision"),
            Some(&decision)
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            &format!("/sync/conflicts/{id}/apply"),
            Some(&json!({"decision_id":"new-record"}))
        )
        .status,
        200
    );
    assert_eq!(
        f.count("SELECT deleted FROM sync_records WHERE id='note'"),
        1
    );
    assert_eq!(
        f.count("SELECT count(*) FROM sync_records WHERE id='retained-note' AND deleted=0"),
        1
    );
    assert_eq!(
        push(&f, &s, &a, &put("guess", "retained-note", 999, "guess")).status,
        409
    );
    let missing = conflict_id(&f, &s, &a, "guess");
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            &format!("/sync/conflicts/{missing}"),
            None
        )
        .body["conflict"]["base_available"],
        false
    );
    assert_eq!(call(&f,&s,&a,"POST",&format!("/sync/conflicts/{missing}/decision"),Some(&json!({"decision_id":"no-guess","expected_version":1,"action":"submit","command":put("no-guess","retained-note",1,"guess"),"confirm":true}))).body["error"],"common_base_unavailable");
    let backup = f.directory.path().join("notes");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    s.stop();
}

#[test]
fn reconciliation_candidate_receipt_and_decision_sql_failures_roll_back_and_rehashed_damage_is_rejected()
 {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(
        push(&f, &s, &a, &put("seed", "note", 0, "base")).status,
        200
    );
    assert_eq!(
        push(&f, &s, &b, &put("remote", "note", 1, "remote")).status,
        200
    );
    f.connection().execute_batch("CREATE TRIGGER reject_conflict_receipt BEFORE INSERT ON sync_requests WHEN NEW.request_id='local' BEGIN SELECT RAISE(ABORT,'fixture-only'); END;").unwrap();
    let body = put("local", "note", 1, "local");
    let before = f.snapshot();
    assert_eq!(push(&f, &s, &a, &body).status, 500);
    assert_eq!(f.snapshot(), before);
    assert_eq!(f.count("SELECT count(*) FROM sync_conflicts"), 0);
    f.connection()
        .execute_batch("DROP TRIGGER reject_conflict_receipt")
        .unwrap();
    assert_eq!(push(&f, &s, &a, &body).status, 409);
    assert_eq!(f.count("SELECT count(*) FROM sync_conflicts"), 1);
    let id = conflict_id(&f, &s, &a, "local");
    let d = json!({"decision_id":"approved","expected_version":2,"action":"submit","confirm":true,"command":put("approved","note",2,"local")});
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
    f.connection().execute_batch("CREATE TRIGGER reject_decision_result BEFORE UPDATE ON sync_decisions BEGIN SELECT RAISE(ABORT,'fixture-only'); END;").unwrap();
    let before = f.snapshot();
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            &format!("/sync/conflicts/{id}/apply"),
            Some(&json!({"decision_id":"approved"}))
        )
        .status,
        500
    );
    assert_eq!(f.snapshot(), before);
    assert_eq!(
        f.count("SELECT count(*) FROM sync_requests WHERE request_id='approved'"),
        0
    );
    f.connection()
        .execute_batch("DROP TRIGGER reject_decision_result")
        .unwrap();
    let applied = call(
        &f,
        &s,
        &a,
        "POST",
        &format!("/sync/conflicts/{id}/apply"),
        Some(&json!({"decision_id":"approved"})),
    );
    assert_eq!(applied.status, 200);
    assert_eq!(
        f.count("SELECT version FROM sync_records WHERE id='note'"),
        3
    );
    let artifact = f.directory.path().join("with-conflicts");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let original = artifact_bytes(&artifact);
    for (name, sql) in [
        (
            "candidate",
            "UPDATE sync_conflicts SET local_json=json_set(local_json,'$.content','forged')",
        ),
        (
            "result",
            "UPDATE sync_decisions SET result_json=json_set(result_json,'$.result.record.content','forged')",
        ),
        (
            "decision",
            "UPDATE sync_decisions SET decision_json=json_set(decision_json,'$.command.operation.content','forged')",
        ),
        (
            "second-success",
            "INSERT INTO sync_decisions
             SELECT 'also-approved',id,client_id,generation,
                json_object('decision_id','also-approved','expected_version',2,'action','keep_remote','confirm',json('true')),
                200,json_object('conflict_id',id,'decision_id','also-approved','result',
                    json_object('kept_remote',json('true'),'current',json(remote_json),'decision_id','also-approved'))
             FROM sync_conflicts",
        ),
        ("limit", "DELETE FROM owner_login_limit"),
        ("owner-epoch", "UPDATE owner_access SET epoch=epoch+1"),
    ] {
        let bad = f.directory.path().join(name);
        fs::create_dir(&bad).unwrap();
        copy_artifact_files(&artifact, &bad);
        let c = Connection::open(bad.join("database.sqlite3")).unwrap();
        c.execute_batch(sql).unwrap();
        c.close().unwrap();
        rehash_artifact(&bad);
        assert!(
            !backup_command(&f, "check", &bad, None)
                .output()
                .unwrap()
                .status
                .success(),
            "accepted forged {name}"
        );
    }
    assert_eq!(artifact_bytes(&artifact), original);
    let restored = restore_fixture(&artifact, "conflict-restore");
    let new = restored.add("new");
    let mut rs = Server::start(&restored);
    assert_eq!(
        call(&restored, &rs, &a, "GET", "/devices/me", None).status,
        401
    );
    let mut terminal = Terminal::new(&restored, &rs, new.clone());
    terminal.sync(&restored, &rs);
    assert_eq!(terminal.item("record", "note")["content"], "local");
    assert_eq!(
        call(
            &restored,
            &rs,
            &new,
            "POST",
            &format!("/sync/conflicts/{id}/apply"),
            Some(&json!({"decision_id":"approved"}))
        )
        .body["error"],
        "decision_not_found"
    );
    let restored_generation = restored.generation();
    assert_ne!(restored_generation, f.generation());
    rs.stop();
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
