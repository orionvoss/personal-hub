use super::*;

#[test]
fn finance_bills_same_key_semantics_dual_device_competition_and_new_process_receipts() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    seed_bills(&f, &s, &a);
    assert_eq!(
        create(&f, &s, &a, "one", "2024-01", terms(31, "expense", "1")).status,
        200
    );
    let p = first(&f, &s, &a, "one");
    let today = p["reference"]["today"].as_str().unwrap();
    let body = confirmation(&p, "race", "+0000.004000000", today);
    let mut other = body.clone();
    other["request_id"] = json!("race-b");
    let (x, y) = thread::scope(|scope| {
        let x = scope.spawn(|| post(&f, &s, &a, &body));
        let y = scope.spawn(|| post(&f, &s, &b, &other));
        (x.join().unwrap(), y.join().unwrap())
    });
    assert_eq!(
        [x.status, y.status]
            .into_iter()
            .filter(|v| *v == 200)
            .count(),
        1
    );
    assert_eq!(
        f.count("SELECT count(*) FROM finance_entries WHERE kind='transaction'"),
        1
    );
    assert_eq!(
        f.count("SELECT count(*) FROM finance_entries WHERE kind='bill_period'"),
        1
    );
    let (winner, loser, header, loser_header, request, failed) = if x.status == 200 {
        (x, y, &a, &b, body, other)
    } else {
        (y, x, &b, &a, other, body)
    };
    let mut same = request.clone();
    same["operation"]["transaction"]["from"]["amount"] = json!("0.004");
    assert_eq!(post(&f, &s, header, &same).body, winner.body);
    same["operation"]["transaction"]["from"]["amount"] = json!("0.005");
    assert_eq!(
        post(&f, &s, header, &same).body["error"],
        "idempotency_key_reused"
    );
    let end = command(&f, &s, &a, "end", "one", 1, json!({"type":"end_bill"}));
    assert_eq!(end.status, 200);
    let noop = command(&f, &s, &a, "no-op", "one", 2, json!({"type":"end_bill"}));
    assert_eq!(noop.body["unchanged"], true);
    assert_eq!(noop.body["changes"], json!([]));
    s.stop();
    let mut s = Server::start(&f);
    assert_eq!(post(&f, &s, header, &request).body, winner.body);
    assert_eq!(post(&f, &s, loser_header, &failed).body, loser.body);
    assert_eq!(
        command(&f, &s, &a, "no-op", "one", 2, json!({"type":"end_bill"})).body,
        noop.body
    );
    let backup = f.directory.path().join("race");
    backup_ok(&f, "create", &f.db, Some(&backup));
    s.stop();
}
