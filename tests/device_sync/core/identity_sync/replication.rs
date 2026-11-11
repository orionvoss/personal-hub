use super::*;

#[test]
fn two_terminals_sync_exact_content_conflicts_idempotency_and_tombstones() {
    let fixture = Fixture::new();
    let a = fixture.add("A");
    let b = fixture.add("B");
    let mut server = Server::start(&fixture);
    let text = "无敏感信息 'quotes'\n准确内容";
    let create = put("same-key", "one", 0, text);
    let created = push(&fixture, &server, &a, &create);
    assert_eq!(created.status, 200);
    assert_eq!(
        created.body,
        json!({"record": {"id": "one", "version": 1, "deleted": false, "content": text}, "sequence": 1})
    );
    let received = pull(&fixture, &server, &b, 0, 100);
    assert_eq!(received.status, 200);
    assert_eq!(
        received.body["changes"][0]["record"],
        created.body["record"]
    );
    assert_eq!(received.body["changes"][0]["device_id"], "A");
    assert_eq!(
        push(
            &fixture,
            &server,
            &b,
            &put("b-change", "one", 1, "B version 2")
        )
        .status,
        200
    );
    let received = pull(&fixture, &server, &a, 1, 100);
    assert_eq!(received.body["changes"][0]["record"]["version"], 2);
    assert_eq!(
        received.body["changes"][0]["record"]["content"],
        "B version 2"
    );

    let winner = push(
        &fixture,
        &server,
        &a,
        &put("a-wins", "one", 2, "A version 3"),
    );
    assert_eq!(winner.status, 200);
    let losing_request = put("b-conflict", "one", 2, "must not overwrite");
    let conflict = push(&fixture, &server, &b, &losing_request);
    assert_eq!(conflict.status, 409);
    assert_eq!(conflict.body["error"], "version_conflict");
    assert_eq!(conflict.body["current"]["version"], 3);
    assert_eq!(
        fixture.count("SELECT version FROM sync_records WHERE id='one'"),
        3
    );
    assert_eq!(fixture.count("SELECT count(*) FROM sync_changes"), 3);
    assert_eq!(
        fixture.rows("SELECT content FROM sync_records WHERE id='one'"),
        vec!["A version 3"]
    );

    let before = fixture.snapshot();
    let replay = push(&fixture, &server, &a, &create);
    assert_eq!(replay.status, 200);
    assert_eq!(replay.body, created.body);
    let reordered = format!(
        "  {{\"operation\":{{\"content\":{},\"type\":\"put\"}},\"base_version\":0,\"record_id\":\"one\",\"request_id\":\"same-key\"}}  ",
        json!(text)
    );
    let reordered = request_text(
        &fixture,
        &server.address,
        Some(&a),
        "POST",
        "/sync/push",
        Some(&reordered),
    );
    assert_eq!(reordered.status, 200);
    assert_eq!(reordered.body, created.body);
    assert_eq!(fixture.snapshot(), before);
    assert_eq!(
        push(
            &fixture,
            &server,
            &a,
            &put("same-key", "one", 0, "different")
        )
        .status,
        409
    );
    assert_eq!(fixture.snapshot(), before);
    // Same key is independent for B and creates a separate, unaffected record.
    assert_eq!(
        push(
            &fixture,
            &server,
            &b,
            &put("same-key", "two", 0, "independent")
        )
        .status,
        200
    );
    let removed = push(&fixture, &server, &a, &delete("delete-one", "one", 3));
    assert_eq!(removed.status, 200);
    assert_eq!(
        removed.body["record"],
        json!({"id": "one", "version": 4, "deleted": true, "content": null})
    );
    let received = pull(&fixture, &server, &b, 4, 100);
    assert_eq!(
        received.body["changes"][0]["record"],
        removed.body["record"]
    );
    let replayed_conflict = push(&fixture, &server, &b, &losing_request);
    assert_eq!(replayed_conflict.status, 409);
    assert_eq!(
        replayed_conflict.body, conflict.body,
        "conflict result is durably idempotent"
    );
    for (key, version) in [
        ("offline-old", 2),
        ("create-again", 0),
        ("restore-current", 4),
    ] {
        let response = push(
            &fixture,
            &server,
            &b,
            &put(key, "one", version, "cannot revive"),
        );
        assert_eq!(response.status, 409);
        assert_eq!(response.body["error"], "record_deleted");
        assert_eq!(response.body["current"]["version"], 4);
    }
    assert_eq!(
        fixture.count("SELECT version FROM sync_records WHERE id='one'"),
        4
    );
    assert_eq!(
        fixture.count("SELECT deleted FROM sync_records WHERE id='one'"),
        1
    );
    assert_eq!(
        fixture.count("SELECT count(*) FROM sync_changes WHERE record_id='one'"),
        4
    );
    assert_eq!(
        fixture.rows("SELECT content FROM sync_records WHERE id='two'"),
        vec!["independent"]
    );
    assert_eq!(fixture.count("SELECT count(*) FROM sync_changes"), 5);
    assert_eq!(
        push(
            &fixture,
            &server,
            &a,
            &delete("missing-delete", "missing", 0)
        )
        .status,
        409
    );
    assert_eq!(
        push(
            &fixture,
            &server,
            &a,
            &put("missing-base", "missing", 3, "absent")
        )
        .status,
        409
    );
    assert_eq!(fixture.count("SELECT count(*) FROM sync_records"), 2);
    server.stop();
}
#[test]
fn pagination_boundaries_acknowledgements_and_client_clock_independence() {
    let fixture = Fixture::new();
    let a = fixture.add("A");
    let b = fixture.add("B");
    let mut server = Server::start(&fixture);
    let empty = pull(&fixture, &server, &b, 0, 2);
    assert_eq!(
        empty.body,
        json!({"changes": [], "next_cursor": 0, "has_more": false, "high_watermark": 0})
    );
    for index in 1..=6 {
        assert_eq!(
            push(
                &fixture,
                &server,
                &a,
                &put(
                    &format!("req-{index}"),
                    &format!("row-{index}"),
                    0,
                    "fixture"
                )
            )
            .status,
            200
        );
    }
    let first = pull(&fixture, &server, &b, 0, 2);
    assert_eq!(first.body["next_cursor"], 2);
    assert_eq!(first.body["high_watermark"], 6);
    assert_eq!(first.body["has_more"], true);
    let mut sequences = vec![1, 2];
    // A new commit between pages is still returned in order, without offset skipping.
    assert_eq!(
        push(
            &fixture,
            &server,
            &a,
            &put("req-7", "row-7", 0, "new during paging")
        )
        .status,
        200
    );
    let mut after = 2;
    loop {
        let page = pull(&fixture, &server, &b, after, 2);
        assert_eq!(page.status, 200);
        for change in page.body["changes"].as_array().unwrap() {
            sequences.push(change["sequence"].as_i64().unwrap());
        }
        after = page.body["next_cursor"].as_i64().unwrap();
        if !page.body["has_more"].as_bool().unwrap() {
            break;
        }
    }
    assert_eq!(sequences, (1..=7).collect::<Vec<_>>());
    assert_eq!(after, 7);
    let empty = pull(&fixture, &server, &b, 7, 2);
    assert_eq!(
        empty.body,
        json!({"changes": [], "next_cursor": 7, "has_more": false, "high_watermark": 7})
    );
    // Exactly one full page at the boundary must not advertise another page.
    assert_eq!(pull(&fixture, &server, &b, 5, 2).body["has_more"], false);
    assert_eq!(
        request(
            &fixture,
            &server.address,
            Some(&b),
            "GET",
            "/devices/me",
            None
        )
        .body["acknowledged_cursor"],
        0
    );
    for _ in 0..2 {
        assert_eq!(
            request(
                &fixture,
                &server.address,
                Some(&b),
                "POST",
                "/sync/ack",
                Some(&json!({"cursor": 7}))
            )
            .status,
            200
        );
    }
    assert_eq!(
        request(
            &fixture,
            &server.address,
            Some(&b),
            "POST",
            "/sync/ack",
            Some(&json!({"cursor": 6}))
        )
        .status,
        409
    );
    for cursor in [-1, 8] {
        assert_eq!(
            request(
                &fixture,
                &server.address,
                Some(&b),
                "POST",
                "/sync/ack",
                Some(&json!({"cursor": cursor}))
            )
            .status,
            400
        );
    }
    for query in [
        "after=-1",
        "after=8",
        "after=x",
        "after=9223372036854775808",
        "after=0&limit=0",
        "limit=201",
        "limit=x",
        "device_id=A",
        "after=0&after=1",
    ] {
        assert_eq!(
            request(
                &fixture,
                &server.address,
                Some(&b),
                "GET",
                &format!("/sync/changes?{query}"),
                None
            )
            .status,
            400
        );
    }
    assert_eq!(
        fixture.count("SELECT acknowledged_cursor FROM devices WHERE id='B'"),
        7
    );
    assert_eq!(
        fixture.count("SELECT acknowledged_cursor FROM devices WHERE id='A'"),
        0
    );
    let pid = server.pid;
    server.stop();
    let mut restarted = Server::start(&fixture);
    assert_ne!(pid, restarted.pid);
    assert_eq!(
        request(
            &fixture,
            &restarted.address,
            Some(&b),
            "GET",
            "/devices/me",
            None
        )
        .body["acknowledged_cursor"],
        7
    );
    assert_eq!(
        pull(&fixture, &restarted, &b, 7, 2).body["changes"],
        json!([])
    );
    restarted.stop();
}
