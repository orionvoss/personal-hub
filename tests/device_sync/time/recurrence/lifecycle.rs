use super::*;

#[test]
fn recurrence_instances_moves_cancellations_metadata_and_delete_are_complete_two_terminal_state() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    let original = create("shared", "shared", standard(), daily());
    let created = post(&f, &s, &a, &original);
    assert_eq!(created.status, 200);
    let initial = query(&f, &s, &a, "2026-10-25", "2026-10-30", "UTC");
    assert_eq!(positions(&initial), [0, 1, 2, 3, 4]);
    let mut expected = initial.body.clone();
    expected["time_zone"] = json!("Pacific/Auckland");
    assert!(query(&f, &s, &a, "2026-10-25", "2026-10-30", "Pacific/Auckland").body == expected);
    let stable = initial.body["events"][1]["id"].clone();
    let moved = instance("move", 1, data("2027-01-01", "2027-01-04"));
    assert_eq!(
        call(
            &f,
            &s,
            &b,
            "PUT",
            "/event-series/shared/instances/1",
            Some(&moved)
        )
        .status,
        200
    );
    assert_eq!(
        positions(&query(&f, &s, &a, "2026-10-25", "2026-10-30", "UTC")),
        [0, 2, 3, 4]
    );
    let entered = query(&f, &s, &a, "2027-01-02", "2027-01-03", "UTC");
    assert_eq!(positions(&entered), [1]);
    assert!(entered.body["events"][0]["id"] == stable);
    assert_eq!(entered.body["events"][0]["nominal_date"], "2026-10-26");
    assert_eq!(
        query(&f, &s, &a, "2027-01-04", "2027-01-05", "UTC").body["events"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/shared/instances/2",
            Some(&remove("cancel", 2))
        )
        .status,
        200
    );
    assert_eq!(
        positions(&query(&f, &s, &a, "2026-10-25", "2026-11-01", "UTC")),
        [0, 3, 4]
    );
    assert_eq!(
        call(&f, &s, &a, "GET", "/event-series/shared/instances/2", None).status,
        404
    );
    let locked = replace(
        "locked",
        3,
        standard(),
        rule("weekly", 1, json!({"type":"never"})),
    );
    let mut locked = locked;
    locked["rule"]["weekdays"] = json!([7]);
    let rejected = call(&f, &s, &a, "PUT", "/event-series/shared", Some(&locked));
    assert_eq!(rejected.status, 409);
    assert_eq!(rejected.body["error"], "series_schedule_locked");
    let mut metadata = standard();
    metadata["title"] = json!("series title changed");
    let updated = call(
        &f,
        &s,
        &a,
        "PUT",
        "/event-series/shared",
        Some(&replace("metadata", 3, metadata, daily())),
    );
    assert_eq!(updated.status, 200);
    assert_eq!(
        updated.body["series"]["data"]["exceptions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(call(&f, &s, &a, "PUT", "/event-series/shared", Some(&locked)).body == rejected.body);
    let out = instance("move-out", 4, data("2028-02-01", "2028-02-02"));
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/shared/instances/1",
            Some(&out)
        )
        .status,
        200
    );
    assert_eq!(
        query(&f, &s, &a, "2027-01-01", "2027-01-05", "UTC").body["events"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        positions(&query(&f, &s, &a, "2028-02-01", "2028-02-02", "UTC")),
        [1]
    );
    let mut ca = Terminal::new(&f, &s, a.clone());
    let mut cb = Terminal::new(&f, &s, b.clone());
    ca.sync(&f, &s);
    cb.sync(&f, &s);
    assert!(ca.state == cb.state);
    assert_eq!(
        ca.item("series", "shared")["data"]["exceptions"][0]["position"],
        1
    );
    let before = f.snapshot();
    assert!(post(&f, &s, &a, &original).body == created.body);
    assert!(f.snapshot() == before);
    let gone = call(
        &f,
        &s,
        &b,
        "DELETE",
        "/event-series/shared",
        Some(&remove("delete", 5)),
    );
    assert_eq!(gone.status, 200);
    assert_eq!(gone.body["series"]["deleted"], true);
    ca.sync(&f, &s);
    cb.sync(&f, &s);
    assert!(ca.state == cb.state);
    assert_eq!(ca.item("series", "shared")["deleted"], true);
    for (start, end) in [
        ("2026-10-25", "2026-10-30"),
        ("2028-02-01", "2028-02-03"),
        ("9998-01-01", "9998-01-02"),
    ] {
        assert!(
            query(&f, &s, &a, start, end, "UTC").body["events"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(
        post(&f, &s, &a, &create("revive", "shared", standard(), daily())).body["error"],
        "series_deleted"
    );
    // Same raw ID and request key in every authority namespace must remain distinct.
    assert_eq!(
        push(&f, &s, &a, &put("shared", "shared", 0, "legacy fixture")).status,
        200
    );
    assert_eq!(call(&f,&s,&a,"POST","/todos",Some(&json!({"request_id":"shared","id":"shared","base_version":0,"title":"todo fixture"}))).status,200);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/events",
            Some(&json!({"request_id":"shared","id":"shared","base_version":0,"data":standard()}))
        )
        .status,
        200
    );
    ca.sync(&f, &s);
    cb.sync(&f, &s);
    assert!(ca.state == cb.state);
    assert_eq!(ca.item("series", "shared")["deleted"], true);
    for kind in ["record", "todo", "event"] {
        assert_eq!(ca.item(kind, "shared")["deleted"], false);
    }
    let backup = f.directory.path().join("all");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    s.stop();
    f.assert_no_credentials_in_logs(&s.log, &[&a, &b]);
}
#[test]
fn recurrence_rule_edits_keep_slot_ids_and_timed_moved_intervals_use_exact_overlap() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    assert_eq!(
        post(&f, &s, &a, &create("edit", "edit", standard(), daily())).status,
        200
    );
    let before = call(&f, &s, &a, "GET", "/event-series/edit/instances/1", None);
    let r = rule("monthly", 2, json!({"type":"until","date":"2027-12-25"}));
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/edit",
            Some(&replace(
                "rule-edit",
                1,
                data("2026-12-25", "2026-12-26"),
                r
            ))
        )
        .status,
        200
    );
    let after = call(&f, &s, &a, "GET", "/event-series/edit/instances/1", None);
    assert!(after.body["instance"]["id"] == before.body["instance"]["id"]);
    assert_eq!(after.body["instance"]["nominal_date"], "2027-02-25");
    let moved = json!({"title":"precise moved","time":{"type":"timed","start_at":"2026-12-31T23:59:59.999999999Z","end_at":"2027-01-02T00:00:00.000000000Z","time_zone":"UTC"}});
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/edit/instances/1",
            Some(&instance("move-exact", 2, moved))
        )
        .status,
        200
    );
    let inside = query(&f, &s, &a, "2027-01-01", "2027-01-02", "UTC");
    assert_eq!(positions(&inside), [1]);
    assert!(inside.body["events"][0]["id"] == before.body["instance"]["id"]);
    assert!(
        query(&f, &s, &a, "2027-01-02", "2027-01-03", "UTC").body["events"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        query(&f, &s, &a, "2027-02-25", "2027-02-26", "UTC").body["events"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let original = query(&f, &s, &a, "2026-12-31", "2027-01-01", "UTC");
    assert_eq!(positions(&original), [1]);
    let again = query(&f, &s, &a, "2026-12-31", "2027-01-01", "UTC");
    assert!(again.body == original.body);
    s.stop();
}
