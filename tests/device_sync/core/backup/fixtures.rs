//! Phase 4 acceptance uses actual CLI/server processes, HTTP and independent SQL.
use super::super::*;

pub(super) fn private_state(connection: &Connection) -> Vec<String> {
    connection.prepare("SELECT json_array(id,hex(token_hash),revoked,acknowledged_cursor,baseline_required,baseline_seen_cursor,sync_scope,baseline_target) FROM devices ORDER BY id")
        .unwrap().query_map([], |row| row.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()
}

pub(super) fn seeded() -> (Fixture, Server, [PathBuf; 4]) {
    let fixture = Fixture::new();
    let headers =
        ["A", "B", "revoked-after-backup", "revoked-before-backup"].map(|id| fixture.add(id));
    let server = Server::start(&fixture);
    for (header, body) in [
        (
            &headers[2],
            put("cached-before-revoke", "revoked-owned", 0, "non-sensitive"),
        ),
        (&headers[0], put("live-create", "live", 0, "version one")),
        (&headers[1], put("live-update", "live", 1, "version two")),
        (&headers[0], put("gone-create", "gone", 0, "temporary")),
        (&headers[0], delete("gone-delete", "gone", 1)),
    ] {
        assert_eq!(push(&fixture, &server, header, &body).status, 200);
    }
    assert_eq!(
        push(
            &fixture,
            &server,
            &headers[1],
            &put("saved-conflict", "live", 1, "conflict")
        )
        .status,
        409
    );
    assert_eq!(
        request(
            &fixture,
            &server.address,
            Some(&headers[0]),
            "POST",
            "/sync/ack",
            Some(&json!({"cursor": 5}))
        )
        .status,
        200
    );
    assert!(
        fixture
            .admin(&["device", "revoke", "revoked-before-backup"])
            .status
            .success()
    );
    fixture
        .connection()
        .execute(
            "INSERT INTO _storage_probe(id,value,revision) VALUES(?1,?2,?3)",
            (9_007_199_254_740_993_i64, "无敏感验收记录", 7),
        )
        .unwrap();
    (fixture, server, headers)
}

pub(super) fn bootstrap(
    fixture: &Fixture,
    server: &Server,
    header: &Path,
) -> HashMap<String, Value> {
    let me = request(
        fixture,
        &server.address,
        Some(header),
        "GET",
        "/devices/me",
        None,
    );
    assert_eq!(me.status, 200);
    assert_eq!(me.body["sync_generation"], fixture.generation());
    assert_eq!(me.body["acknowledged_cursor"], 0);
    assert_eq!(me.body["baseline_required"], true);
    let mut cursor = 0;
    let mut records = HashMap::new();
    loop {
        let page = pull(fixture, server, header, cursor, 2);
        assert_eq!(page.status, 200);
        for change in page.body["changes"].as_array().unwrap() {
            let record = &change["record"];
            records.insert(record["id"].as_str().unwrap().to_owned(), record.clone());
        }
        cursor = page.body["next_cursor"].as_i64().unwrap();
        assert_eq!(
            request(
                fixture,
                &server.address,
                Some(header),
                "POST",
                "/sync/ack",
                Some(&json!({"cursor": cursor}))
            )
            .status,
            200
        );
        if page.body["has_more"] == false {
            break;
        }
    }
    assert_eq!(
        request(
            fixture,
            &server.address,
            Some(header),
            "GET",
            "/devices/me",
            None
        )
        .body["baseline_required"],
        false
    );
    records
}
