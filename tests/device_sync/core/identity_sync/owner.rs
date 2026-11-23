use super::*;

#[test]
fn local_owner_controls_provisioning_and_revocation_and_no_remote_enrollment_exists() {
    let fixture = Fixture::new();
    let mut server = Server::start(&fixture);
    assert_eq!(fixture.count("SELECT count(*) FROM devices"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_records"), 0);
    for (method, path) in [
        ("GET", "/devices/me"),
        ("GET", "/sync/changes"),
        ("POST", "/sync/push"),
        ("POST", "/sync/ack"),
    ] {
        assert_eq!(
            request(&fixture, &server.address, None, method, path, None).status,
            401
        );
    }
    for path in ["/devices", "/devices/register", "/owner", "/init"] {
        assert_eq!(
            request(
                &fixture,
                &server.address,
                None,
                "POST",
                path,
                Some(&json!({}))
            )
            .status,
            404
        );
    }
    let a = fixture.add("A");
    let b = fixture.add("B");
    let me = request(
        &fixture,
        &server.address,
        Some(&a),
        "GET",
        "/devices/me",
        None,
    );
    assert_eq!(me.status, 200);
    assert_eq!(
        me.body,
        json!({"device_id": "A", "acknowledged_cursor": 0, "sync_generation": fixture.generation(), "baseline_required": false, "sync_protocol": SYNC_PROTOCOL.parse::<i64>().unwrap()})
    );
    assert!(
        fs::read(&a).unwrap() != fs::read(&b).unwrap(),
        "credentials must be independent"
    );

    let existing = fixture.directory.path().join("duplicate.header");
    assert!(
        !fixture
            .command()
            .args(["device", "add", "A"])
            .arg(&existing)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(!existing.exists());
    let before = fs::read(&a).unwrap();
    assert!(
        !fixture
            .command()
            .args(["device", "add", "C"])
            .arg(&a)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        fs::read(&a).unwrap() == before,
        "existing credential file must not be overwritten"
    );
    let link = fixture.directory.path().join("link.header");
    symlink(&a, &link).unwrap();
    assert!(
        !fixture
            .command()
            .args(["device", "add", "C"])
            .arg(&link)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(fixture.count("SELECT count(*) FROM devices"), 2);

    let header = fs::read_to_string(&a).unwrap();
    let forged = fixture.header("forged.header", &header.replace(".A.", ".B."));
    let wrong = fixture.header(
        "wrong.header",
        &format!("Authorization: Bearer phub1.A.{}\n", "0".repeat(64)),
    );
    let duplicate = fixture.header("two.header", &format!("{header}{header}"));
    let basic = fixture.header("basic.header", &header.replace("Bearer ", "Basic "));
    for invalid in [&forged, &wrong, &duplicate, &basic] {
        assert_eq!(
            request(
                &fixture,
                &server.address,
                Some(invalid),
                "GET",
                "/devices/me",
                None
            )
            .status,
            401
        );
    }
    let mut forged_body = put("forged", "one", 0, "test");
    forged_body["device_id"] = json!("B");
    assert_eq!(push(&fixture, &server, &a, &forged_body).status, 400);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_records"), 0);
    let cached = put("cached", "one", 0, "test");
    assert_eq!(push(&fixture, &server, &a, &cached).status, 200);
    let snapshot = fixture.snapshot();
    assert!(fixture.admin(&["device", "revoke", "A"]).status.success());
    assert!(fixture.admin(&["device", "revoke", "A"]).status.success());
    assert!(
        !fixture
            .admin(&["device", "revoke", "unknown"])
            .status
            .success()
    );
    for (method, path, body) in [
        ("GET", "/devices/me", None),
        ("GET", "/sync/changes", None),
        ("POST", "/sync/push", Some(&cached)),
        ("POST", "/sync/ack", Some(&json!({"cursor": 1}))),
    ] {
        assert_eq!(
            request(&fixture, &server.address, Some(&a), method, path, body).status,
            401
        );
    }
    assert_eq!(&fixture.snapshot()[..3], &snapshot[..3]);
    assert_eq!(
        request(
            &fixture,
            &server.address,
            Some(&b),
            "GET",
            "/devices/me",
            None
        )
        .status,
        200
    );
    server.stop();
    fixture.assert_no_credentials_in_logs(&server.log, &[&a, &b]);
}
