use super::*;

#[test]
fn titles_unicode_byte_boundaries_strict_inputs_authentication_and_protocol_gates() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    for value in ["", " \t\r\n", "\u{2003}\u{3000}", "x\0y"] {
        assert_eq!(
            post(&f, &s, &a, &create("invalid", "id", value)).status,
            400
        );
    }
    for value in ["a".repeat(1025), "🦀".repeat(257)] {
        assert_eq!(
            post(&f, &s, &a, &create("invalid", "id", &value)).status,
            400
        );
    }
    for (id, value) in [
        ("ascii", "a".repeat(1024)),
        ("unicode", "🦀".repeat(256)),
        ("one", "中".to_owned()),
        ("exact", "  e\u{301} \n".to_owned()),
    ] {
        assert_eq!(post(&f, &s, &a, &create(id, id, &value)).status, 200);
        assert!(
            call(&f, &s, &a, "GET", &format!("/todos/{id}"), None).body["todo"]["title"] == value
        );
    }
    for body in [
        create("", "bad", "title"),
        create("id", "bad.id", "title"),
        create("id", &"a".repeat(65), "title"),
        json!({"request_id":"i","id":"i","base_version":1,"title":"valid"}),
        json!({"request_id":"i","id":"i","base_version":0,"title":3}),
        json!({"request_id":"i","id":"i","base_version":0,"title":"valid","device_id":"B"}),
        json!({"request_id":"i","id":"i","base_version":0,"title":"valid","completed":"true"}),
        json!({"request_id":"i","id":"i","base_version":0.5,"title":"valid"}),
    ] {
        assert_eq!(post(&f, &s, &a, &body).status, 400);
    }
    for raw in [
        r#"{"request_id":"x","request_id":"y","id":"x","base_version":0,"title":"ok"}"#,
        r#"{"request_id":"x","id":"x","base_version":0,"title":"ok","title":"other"}"#,
        r#"{"request_id":"x","id":"x","base_version":0,"title":"\ud800"}"#,
        "{}",
        "[]",
        "null",
    ] {
        assert_eq!(
            request_text(&f, &s.address, Some(&a), "POST", "/todos", Some(raw)).status,
            400
        );
    }
    for (method, path, body) in [
        (
            "PUT",
            "/todos/one/title",
            json!({"request_id":"bad","base_version":1,"title":" " }),
        ),
        (
            "PUT",
            "/todos/one/title",
            json!({"request_id":"bad","base_version":1,"title":false}),
        ),
        (
            "PUT",
            "/todos/one/title",
            json!({"request_id":"bad","base_version":1,"title":"ok","id":"other"}),
        ),
        (
            "PUT",
            "/todos/one/completion",
            json!({"request_id":"bad","base_version":1,"completed":"true"}),
        ),
        (
            "PUT",
            "/todos/one/completion",
            json!({"request_id":"bad","base_version":1,"completed":null}),
        ),
        (
            "PUT",
            "/todos/one/completion",
            json!({"request_id":"bad","base_version":-1,"completed":true}),
        ),
        (
            "DELETE",
            "/todos/one",
            json!({"request_id":"bad","base_version":1,"completed":true}),
        ),
        ("DELETE", "/todos/bad.id", remove("bad", 1)),
    ] {
        assert_eq!(call(&f, &s, &a, method, path, Some(&body)).status, 400);
    }
    for path in [
        "/todos?status=x",
        "/todos?status=all&status=completed",
        "/todos?limit=1",
        "/todos/bad.id",
        "/todos/%FF",
    ] {
        assert_eq!(call(&f, &s, &a, "GET", path, None).status, 400);
    }
    assert_eq!(call(&f, &s, &a, "GET", "/todos/missing", None).status, 404);
    assert_eq!(
        post(&f, &s, &a, &create("long", &"z".repeat(64), "valid")).status,
        200
    );
    let wrong = f.header(
        "wrong.header",
        &format!("Authorization: Bearer phub1.A.{}\n", "0".repeat(64)),
    );
    let before = f.snapshot();
    let generation = f.generation();
    for (method, path, body) in [
        ("GET", "/todos", None),
        ("GET", "/todos/one", None),
        ("GET", "/todos/%FF", None),
        (
            "POST",
            "/todos",
            Some(create("forbidden", "new", "blocked")),
        ),
        (
            "PUT",
            "/todos/one/title",
            Some(title("forbidden", 1, "blocked")),
        ),
        (
            "PUT",
            "/todos/one/completion",
            Some(completed("forbidden", 1, true)),
        ),
        ("DELETE", "/todos/one", Some(remove("forbidden", 1))),
    ] {
        for header in [None, Some(wrong.as_path())] {
            assert_eq!(
                request_headers(
                    &f,
                    &s.address,
                    header,
                    method,
                    path,
                    body.as_ref().map(Value::to_string).as_deref(),
                    (None, None)
                )
                .status,
                401
            );
        }
        assert_eq!(
            request_headers(&f, &s.address, Some(&a), method, path, None, (None, None)).body["error"],
            "sync_generation_required"
        );
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                None,
                (Some("bad"), None)
            )
            .body["error"],
            "invalid_sync_generation"
        );
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                None,
                (Some(&"f".repeat(64)), Some("2"))
            )
            .body["error"],
            "sync_generation_mismatch"
        );
        for protocol in [None, Some("1"), Some("2"), Some("bad")] {
            let r = request_headers(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                None,
                (Some(&generation), protocol),
            );
            assert_eq!(r.status, 409);
            assert_eq!(r.body["error"], "sync_protocol_upgrade_required");
        }
    }
    for (path, body) in [
        ("/todos/%FF/title", title("bad-path", 1, "valid")),
        ("/todos/%FF/completion", completed("bad-path", 1, true)),
    ] {
        assert_eq!(
            call(&f, &s, &a, "PUT", path, Some(&body)).body["error"],
            "invalid_todo_id"
        );
        assert_eq!(
            request_headers(&f, &s.address, None, "PUT", path, None, (None, None)).status,
            401
        );
    }
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/todos/%FF",
            Some(&remove("bad-path", 1))
        )
        .body["error"],
        "invalid_todo_id"
    );
    // Old clients cannot read partial streams, push records, or acknowledge mixed history.
    for (method, path, body) in [
        ("GET", "/sync/changes", None),
        ("POST", "/sync/ack", Some(json!({"cursor":0}))),
        (
            "POST",
            "/sync/push",
            Some(put("old", "record", 0, "legacy")),
        ),
    ] {
        let body = body.map(|v| v.to_string());
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                body.as_deref(),
                (Some(&generation), None)
            )
            .body["error"],
            "sync_protocol_upgrade_required"
        );
    }
    let auth = fs::read_to_string(&a).unwrap();
    for (name, extra) in [
        (
            "double-generation",
            format!(
                "X-Personal-Hub-Generation: {generation}\nX-Personal-Hub-Generation: {generation}\n"
            ),
        ),
        (
            "double-protocol",
            "X-Personal-Hub-Sync-Protocol: 2\n".to_owned(),
        ),
    ] {
        let header = f.header(name, &format!("{auth}{extra}"));
        let r = request_text_generation(
            &f,
            &s.address,
            Some(&header),
            "GET",
            "/todos",
            None,
            Some(&generation),
        );
        assert_eq!(
            r.body["error"],
            if name == "double-generation" {
                "invalid_sync_generation"
            } else {
                "sync_protocol_upgrade_required"
            }
        );
    }
    assert!(
        f.snapshot() == before,
        "invalid requests changed persisted state"
    );
    assert!(f.admin(&["device", "revoke", "A"]).status.success());
    for path in ["/todos", "/todos/one"] {
        assert_eq!(call(&f, &s, &a, "GET", path, None).status, 401);
    }
    assert_eq!(post(&f, &s, &a, &create("one", "one", "中")).status, 401);
    assert_eq!(call(&f, &s, &b, "GET", "/todos", None).status, 200);
    s.stop();
}
