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
        "project" => project_request(put(key, id, version, text)),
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
        "project",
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
    let high = f.count("SELECT max(sequence) FROM object_changes");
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
    assert_eq!(f.count("SELECT max(sequence) FROM object_changes"), high);
    assert_eq!(
        f.count(
            "SELECT count(*) FROM sqlite_schema WHERE name IN ('sync_conflicts','sync_decisions')"
        ),
        0
    );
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
    assert_eq!(
        pull(&f, &s, &a, 1, 1).body["changes"][0]["project"]["data"]["description"],
        "共同文本\n远端追加\n"
    );
    assert_eq!(
        f.count("SELECT version FROM time_projects WHERE id='note'"),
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
    assert_eq!(
        push(
            &f,
            &s,
            &a,
            &put("new-record", "retained-note", 0, "保留这段离线内容")
        )
        .status,
        200
    );
    assert_eq!(
        f.count("SELECT deleted FROM time_projects WHERE id='note'"),
        1
    );
    assert_eq!(
        f.count("SELECT count(*) FROM time_projects WHERE id='retained-note' AND deleted=0"),
        1
    );
    assert_eq!(
        push(&f, &s, &a, &put("guess", "retained-note", 999, "guess")).status,
        409
    );
    s.stop();
}

#[test]
fn stale_edits_do_not_overwrite_a_third_change_after_restart() {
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
    let a = Replica::open(&f, &s, ah.clone(), "alpha");
    let normal = call(&f, &s, &bh, "GET", "/events/meeting", None);
    assert_eq!(normal.body["event"]["version"], 3);
    assert_eq!(normal.body["event"]["data"]["location"], "另一地点");
    assert_eq!(
        normal.body["event"]["data"]["description"],
        "第三端又改了描述"
    );
    assert_eq!(
        a.operation("local-title").body,
        json!({"request_id":"local-title","base_version":1,"data":event("local title")})
            .to_string()
    );
    s.stop();
}

#[test]
fn stale_writes_preserve_each_domain_and_immutable_bill_facts() {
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
        let mut retry = local.2;
        retry["request_id"] = json!(format!("reviewed-{kind}"));
        retry["base_version"] = json!(2);
        let result = call(&f, &s, &a, &local.0, &local.1, Some(&retry));
        assert_eq!(result.status, 200);
        assert_eq!(result.body[domain(kind)]["version"], 3);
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
    let high = f.count("SELECT max(sequence) FROM object_changes");
    assert_eq!(
        call(&f, &s, &a, "POST", "/finance/commands", Some(&confirm)).status,
        409
    );
    assert_eq!(f.count("SELECT max(sequence) FROM object_changes"), high);
    s.stop();
}

#[test]
fn rejected_receipts_roll_back_and_replay_without_overwriting_authority() {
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
    f.connection().execute_batch("CREATE TRIGGER reject_conflict_receipt BEFORE INSERT ON project_requests WHEN NEW.request_id='local' BEGIN SELECT RAISE(ABORT,'fixture-only'); END;").unwrap();
    let body = put("local", "note", 1, "local");
    let before = f.snapshot();
    assert_eq!(push(&f, &s, &a, &body).status, 500);
    assert_eq!(f.snapshot(), before);
    f.connection()
        .execute_batch("DROP TRIGGER reject_conflict_receipt")
        .unwrap();
    assert_eq!(push(&f, &s, &a, &body).status, 409);
    let before = f.snapshot();
    let replay = push(&f, &s, &a, &body);
    assert_eq!(replay.status, 409);
    assert_eq!(replay.body["current"]["data"]["description"], "remote");
    assert_eq!(before, f.snapshot());
    let artifact = f.directory.path().join("with-receipts");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    assert_corruptions_rejected(
        &f,
        &artifact,
        &[(
            "changed-current",
            "UPDATE project_requests SET response_json=json_set(response_json,'$.current.data.description','tampered') WHERE request_id='local'",
        )],
    );
    s.stop();
}
