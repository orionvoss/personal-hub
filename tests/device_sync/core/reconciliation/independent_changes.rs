use super::*;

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
