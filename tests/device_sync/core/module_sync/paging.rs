use super::*;

#[test]
fn module_sync_byte_pages_survive_delivery_and_ack_loss_with_global_gaps() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut s = Server::start(&f);
    let writer = program_header(&f, &key_login(&f, &s, &key, None, true));
    let content = "\u{1}".repeat(64 * 1024);
    for n in 0..5 {
        note(&f, &s, &writer, &format!("large-{n}"), &content);
        todo(&f, &s, &writer, &format!("gap-{n}"));
    }
    let login = module_login(&f, &s, &key, "material", None);
    let h = module_header(&f, &login);
    let mut app = ModuleReplica::open(&f, &s, h.clone(), "material");
    let first = app.page(&f, &s, 200);
    assert_eq!(first.status, 200);
    assert!(first.bytes.len() <= 1024 * 1024);
    assert_eq!(first.body["changes"].as_array().unwrap().len(), 2);
    assert_eq!(first.body["changes"][0]["sequence"], 1);
    assert_eq!(first.body["changes"][1]["sequence"], 3);
    assert_eq!(first.body["high_watermark"], 10);
    note(
        &f,
        &s,
        &writer,
        "after-baseline-target",
        "late independent note",
    );
    let repeated = app.page(&f, &s, 1);
    assert_eq!(
        repeated.body, first.body,
        "unacknowledged baseline page is unchanged"
    );
    assert_eq!(
        app.request(
            &f,
            &s,
            "POST",
            "/sync/modules/material/ack",
            Some(&json!({"cursor":2}))
        )
        .status,
        409
    );
    assert_eq!(
        app.request(
            &f,
            &s,
            "GET",
            &format!(
                "/sync/modules/material/changes?after={}&limit=200",
                first.body["next_cursor"]
            ),
            None
        )
        .status,
        409
    );
    app.accept(&first); // Lose the ACK before it reaches the server.
    drop(app);
    s.stop();
    s = Server::start(&f);
    let mut app = ModuleReplica::open(&f, &s, h.clone(), "material");
    assert_eq!(
        app.request(&f, &s, "GET", "/devices/me", None).body["acknowledged_cursor"],
        0
    );
    assert_eq!(app.ack(&f, &s).status, 200);
    assert_eq!(
        app.ack(&f, &s).status,
        200,
        "exact ACK replay remains valid"
    );
    let second = app.page(&f, &s, 200);
    assert_eq!(second.body["changes"].as_array().unwrap().len(), 2);
    assert!(second.bytes.len() <= 1024 * 1024);
    app.accept(&second);
    let lost_reply = app.ack(&f, &s); // Server commits, client loses the response.
    assert_eq!(lost_reply.status, 200);
    drop(app);
    s.stop();
    s = Server::start(&f);
    let mut app = ModuleReplica::open(&f, &s, h, "material");
    app.sync(&f, &s, 200);
    assert_eq!(app.cursor(), 10);
    assert_eq!(app.records().len(), 5);
    for snapshot in app.records().values() {
        assert_eq!(
            snapshot["data"]["content"], content,
            "escaped content is never truncated"
        );
    }
    app.sync(&f, &s, 200);
    assert_eq!(app.cursor(), 11);
    assert_eq!(app.records().len(), 6);
    assert!(
        !fs::read_to_string(&app.path)
            .unwrap()
            .contains("time-private-gap")
    );
    s.stop();
}
