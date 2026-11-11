use super::*;
use std::collections::BTreeSet;

#[test]
fn module_sync_five_durable_clients_store_only_their_domain_across_restart() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = mail_provider::MailProvider::start();
    let mut command = f.command();
    peer.configure(&mut command);
    let mut s = Server::start_command(&f, command);
    let global_login = key_login(&f, &s, &key, None, true);
    let writer = program_header(&f, &global_login);
    seed_domains(&f, &s, &writer);
    let initial_high = f.count("SELECT max(sequence) FROM sync_changes");
    let mut apps = Vec::new();
    let mut logins = Vec::new();
    for scope in ["time", "finance", "material", "mail", "vault"] {
        let login = module_login(&f, &s, &key, scope, None);
        let h = module_header(&f, &login);
        let me = call(&f, &s, &h, "GET", "/devices/me", None);
        assert_eq!(me.body["baseline_required"], true);
        let mut app = ModuleReplica::open(&f, &s, h, scope);
        app.sync(&f, &s, 1);
        assert_eq!(
            app.cursor(),
            initial_high,
            "last page advances over unrelated tail"
        );
        let expected = match scope {
            "time" => 5,
            "mail" | "vault" => 2,
            _ => 1,
        };
        assert_eq!(app.records().len(), expected);
        let stored = fs::read_to_string(&app.path).unwrap();
        for other in ["time", "finance", "material", "mail"] {
            if other != scope {
                assert!(
                    !stored.contains(&format!("{other}-private")),
                    "cross-module plaintext persisted"
                );
            }
        }
        if scope == "time" {
            let kinds: BTreeSet<_> = app
                .records()
                .keys()
                .map(|k| k.split(':').next().unwrap())
                .collect();
            assert_eq!(
                kinds,
                BTreeSet::from(["todo", "event", "series", "project", "todo_series"])
            );
        }
        assert_eq!(
            app.request(&f, &s, "GET", "/devices/me", None).body["baseline_required"],
            false
        );
        logins.push(login.body["client"].clone());
        apps.push(app);
    }
    let cursors: Vec<_> = apps.iter().map(ModuleReplica::cursor).collect();
    // Explicit writes by one module do not populate another module's local file.
    todo(&f, &s, &apps[0].header, "native-time");
    account(&f, &s, &apps[1].header, "native-wallet");
    note(
        &f,
        &s,
        &apps[2].header,
        "native-note",
        "material-private-later",
    );
    assert_eq!(
        apps.iter().map(ModuleReplica::cursor).collect::<Vec<_>>(),
        cursors
    );
    drop(apps);
    s.stop();
    let mut command = f.command();
    peer.configure(&mut command);
    s = Server::start_command(&f, command);
    for (scope, client) in ["time", "finance", "material", "mail", "vault"]
        .into_iter()
        .zip(logins)
    {
        let login = module_login(&f, &s, &key, scope, Some(client.clone()));
        assert_eq!(login.body["client"], client);
        let h = module_header(&f, &login);
        let mut app = ModuleReplica::open(&f, &s, h, scope);
        app.sync(&f, &s, 2);
        let expected = match scope {
            "time" => 6,
            _ => 2,
        };
        assert_eq!(app.records().len(), expected, "{scope}");
        assert_eq!(
            app.cursor(),
            f.count("SELECT max(sequence) FROM sync_changes")
        );
    }
    // An unchanged all client still sees the complete global stream.
    assert_eq!(
        call(&f, &s, &writer, "GET", "/devices/me", None).body["sync_scope"],
        Value::Null
    );
    let global = pull(&f, &s, &writer, 0, 200);
    assert_eq!(global.status, 200);
    assert_eq!(global.body["changes"].as_array().unwrap().len(), 14);
    let kinds: BTreeSet<_> = global.body["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["entity_type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds.len(), 9);
    assert_eq!(
        call(
            &f,
            &s,
            &writer,
            "POST",
            "/sync/ack",
            Some(&json!({"cursor":global.body["next_cursor"]}))
        )
        .status,
        200
    );
    peer.assert_clean();
    s.stop();
}

#[test]
fn module_sync_empty_pages_require_delivery_and_freeze_until_ack() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut s = Server::start(&f);
    let writer = program_header(&f, &key_login(&f, &s, &key, None, true));
    let login = module_login(&f, &s, &key, "time", None);
    let mut app = ModuleReplica::open(&f, &s, module_header(&f, &login), "time");
    assert_eq!(
        app.ack(&f, &s).status,
        200,
        "replaying the original ack is harmless"
    );
    assert_eq!(
        app.request(&f, &s, "GET", "/devices/me", None).body["baseline_required"],
        true
    );
    let premature = app.request(
        &f,
        &s,
        "POST",
        "/todos",
        Some(&json!({"request_id":"too-early","id":"too-early","base_version":0,"title":"not permitted yet"})),
    );
    assert_eq!(premature.status, 409);
    assert_eq!(premature.body["error"], "baseline_required");
    let empty = app.page(&f, &s, 200);
    assert_eq!(empty.status, 200);
    assert_eq!(empty.body["changes"], json!([]));
    assert_eq!(empty.body["next_cursor"], 0);
    todo(&f, &s, &writer, "arrived-after-empty");
    let repeated = app.page(&f, &s, 1);
    assert_eq!(repeated.body["changes"], json!([]));
    assert_eq!(repeated.body["next_cursor"], 0);
    assert_eq!(
        repeated.body["high_watermark"], 0,
        "initial baseline target is frozen"
    );
    app.accept(&empty);
    assert_eq!(app.ack(&f, &s).status, 200);
    assert_eq!(
        app.request(&f, &s, "GET", "/devices/me", None).body["baseline_required"],
        false
    );
    app.sync(&f, &s, 200);
    assert!(app.records().contains_key("todo:arrived-after-empty"));
    // No local-domain mutation: an empty page still advances past other data.
    account(&f, &s, &writer, "only-finance");
    let empty = app.page(&f, &s, 200);
    assert_eq!(empty.body["changes"], json!([]));
    assert_eq!(empty.body["next_cursor"], 2);
    todo(&f, &s, &writer, "arrived-during-empty");
    let repeated = app.page(&f, &s, 1);
    assert_eq!(repeated.body["changes"], json!([]));
    assert_eq!(repeated.body["next_cursor"], 2);
    app.accept(&empty);
    assert_eq!(app.ack(&f, &s).status, 200);
    app.sync(&f, &s, 200);
    assert!(app.records().contains_key("todo:arrived-during-empty"));
    s.stop();
}
