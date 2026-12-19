//! Independent, durable per-module clients against the normal HTTP service.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::collections::BTreeSet;

fn post(f: &Fixture, s: &Server, h: &Path, path: &str, body: Value) -> Value {
    let result = call(f, s, h, "POST", path, Some(&body));
    assert_eq!(result.status, 200, "{path}: {}", result.body);
    result.body
}

fn todo(f: &Fixture, s: &Server, h: &Path, id: &str) {
    post(
        f,
        s,
        h,
        "/todos",
        json!({"request_id":id,"id":id,"base_version":0,"title":format!("time-private-{id}")}),
    );
}

fn note(f: &Fixture, s: &Server, h: &Path, id: &str, content: &str) {
    post(
        f,
        s,
        h,
        "/materials/commands",
        json!({"request_id":id,"material_id":id,"base_version":0,"operation":{"type":"create","kind":"note","data":{"title":id,"collection":"","tags":[],"links":[],"content":content,"url":null,"file":null}}}),
    );
}

fn account(f: &Fixture, s: &Server, h: &Path, id: &str) {
    post(
        f,
        s,
        h,
        "/finance/commands",
        json!({"request_id":id,"id":id,"base_version":0,"operation":{"type":"put","data":{"type":"account","name":format!("finance-private-{id}"),"currencies":[{"id":format!("{id}-cny"),"currency":"CNY","initial":"0.00000001","start_date":"2024-01-01"}]}}}),
    );
}

fn event_data() -> Value {
    json!({"title":"time-private-event","description":"time-private-description","location":"","time":{"type":"all_day","start_date":"2024-01-01","end_date":"2024-01-02"}})
}

fn seed_domains(f: &Fixture, s: &Server, h: &Path) {
    todo(f, s, h, "initial-todo");
    account(f, s, h, "wallet");
    note(f, s, h, "initial-note", "material-private-content");
    post(
        f,
        s,
        h,
        "/events",
        json!({"request_id":"event","id":"event","base_version":0,"data":event_data()}),
    );
    post(
        f,
        s,
        h,
        "/mail/accounts",
        json!({"request_id":"mailbox","id":"mailbox","base_version":0,"provider":"graph","config_id":"graph","label":"mail-private-account"}),
    );
    post(
        f,
        s,
        h,
        "/projects",
        json!({"request_id":"project","id":"project","base_version":0,"data":{"kind":"project","title":"time-private-project","description":"","start_date":null,"end_date":null,"parent_id":null}}),
    );
    post(
        f,
        s,
        h,
        "/vault/header",
        json!({"request_id":"header","base_version":0,"data":{"format":1,"vault_id":"isolated-vault","key_id":"key","kdf":{"name":"PBKDF2","hash":"SHA-256","iterations":600000,"salt":STANDARD.encode([1u8;16])},"wrap":{"iv":STANDARD.encode([2u8;12]),"ciphertext":STANDARD.encode([3u8;48])}}}),
    );
    post(
        f,
        s,
        h,
        "/event-series",
        json!({"request_id":"series","id":"series","base_version":0,"data":event_data(),"rule":{"frequency":"monthly","interval":1,"weekdays":[],"ending":{"type":"count","count":4}}}),
    );
    post(
        f,
        s,
        h,
        "/todo-series",
        json!({"request_id":"todo-series","id":"todo-series","base_version":0,"data":{"title":"time-private-repeat","start_date":"2024-01-01","ended_on":null,"rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":4}},"relations":{"parent_id":null,"primary_project_id":"project","project_ids":[]}}}),
    );
    post(
        f,
        s,
        h,
        "/mail/accounts",
        json!({"request_id":"second-mailbox","id":"second-mailbox","base_version":0,"provider":"gmail","config_id":"gmail","label":"mail-private-second-account"}),
    );
    post(
        f,
        s,
        h,
        "/vault/items",
        json!({"request_id":"vault-item","id":"vault-item","base_version":0,"data":{"format":1,"vault_id":"isolated-vault","key_id":"key","revision_id":"revision-one","iv":STANDARD.encode([4u8;12]),"ciphertext":STANDARD.encode([5u8;32])}}),
    );
}

fn rejected(response: Response, code: &str) {
    assert_eq!(response.status, 409, "{}", response.body);
    assert_eq!(response.body["error"], code);
}

#[test]
fn module_sync_scope_is_immutable_and_routes_never_fall_back_to_global() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut s = Server::start(&f);
    let login = module_login(&f, &s, &key, "time", None);
    let browser_login = f.header(
        "scoped-browser-login.headers",
        &format!(
            "X-Personal-Hub-Login: 1\nOrigin: http://{}\nCookie: {}\n",
            s.address,
            browser_entry(&f)
        ),
    );
    let browser = call(
        &f,
        &s,
        &browser_login,
        "POST",
        "/auth/login",
        Some(&json!({"auth_key":auth_key(&key),"program":false,"sync_scope":"time"})),
    );
    assert_eq!(browser.status, 400);
    assert_eq!(
        browser.body["error"],
        "module_sync_requires_program_session"
    );
    let h = module_header(&f, &login);
    let bare = program_header(&f, &login);
    let client = login.body["client"].clone();
    rejected(
        module_login(&f, &s, &key, "finance", Some(client.clone())),
        "sync_scope_mismatch",
    );
    rejected(
        key_login(&f, &s, &key, Some(client.clone()), true),
        "sync_scope_mismatch",
    );
    let same = module_login(&f, &s, &key, "time", Some(client));
    assert_eq!(same.status, 200);
    assert_eq!(same.body["client"], login.body["client"]);
    for (i, suffix) in [
        "",
        "X-Personal-Hub-Module-Sync-Protocol: 2\n",
        "X-Personal-Hub-Module-Sync-Protocol: 3\nX-Personal-Hub-Module-Sync-Protocol: 3\n",
    ]
    .into_iter()
    .enumerate()
    {
        let bad = f.header(
            &format!("bad-module-{i}.headers"),
            &(fs::read_to_string(&bare).unwrap() + suffix),
        );
        rejected(
            call(
                &f,
                &s,
                &bad,
                "GET",
                "/sync/modules/time/changes?after=0&limit=2",
                None,
            ),
            "module_sync_protocol_upgrade_required",
        );
    }
    for (method, path, body) in [
        ("GET", "/sync/changes?after=0&limit=2", None),
        ("POST", "/sync/ack", Some(json!({"cursor": 0}))),
        (
            "POST",
            "/sync/push",
            Some(put("not-global", "record", 0, "forbidden")),
        ),
    ] {
        rejected(
            call(&f, &s, &h, method, path, body.as_ref()),
            "module_sync_required",
        );
    }
    rejected(
        call(
            &f,
            &s,
            &h,
            "GET",
            "/sync/modules/finance/changes?after=0",
            None,
        ),
        "sync_scope_mismatch",
    );
    let all = program_header(&f, &key_login(&f, &s, &key, None, true));
    let all_module = f.header(
        "all-module.headers",
        &(fs::read_to_string(&all).unwrap()
            + &format!("X-Personal-Hub-Module-Sync-Protocol: {MODULE_SYNC_PROTOCOL}\n")),
    );
    rejected(
        call(
            &f,
            &s,
            &all_module,
            "GET",
            "/sync/modules/time/changes?after=0",
            None,
        ),
        "sync_scope_mismatch",
    );
    let mut app = ModuleReplica::open(&f, &s, h, "time");
    app.sync(&f, &s, 200);
    todo(&f, &s, &app.header, "allowed");
    assert_eq!(
        app.request(&f, &s, "GET", "/todos/allowed", None).status,
        200
    );
    let before = f.count("SELECT max(sequence) FROM sync_changes");
    for path in [
        "/materials/entries",
        "/finance/accounts",
        "/mail/accounts",
        "/vault/status",
    ] {
        rejected(
            app.request(&f, &s, "GET", path, None),
            "sync_scope_mismatch",
        );
    }
    rejected(app.request(&f, &s, "POST", "/materials/commands", Some(&json!({"request_id":"foreign","material_id":"foreign","base_version":0,"operation":{"type":"create","kind":"note","data":{"title":"foreign","collection":"","tags":[],"links":[],"content":"must not write","url":null,"file":null}}}))), "sync_scope_mismatch");
    assert_eq!(f.count("SELECT max(sequence) FROM sync_changes"), before);
    assert_eq!(f.count("SELECT count(*) FROM material_entries"), 0);
    s.stop();
}

#[test]
fn module_sync_conflicts_history_search_and_references_respect_the_domain_boundary() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut s = Server::start(&f);
    let writer = program_header(&f, &key_login(&f, &s, &key, None, true));
    todo(&f, &s, &writer, "task");
    note(
        &f,
        &s,
        &writer,
        "material-private-title",
        "material-private-body",
    );
    let login = module_login(&f, &s, &key, "time", None);
    let mut app = ModuleReplica::open(&f, &s, module_header(&f, &login), "time");
    app.sync(&f, &s, 2);
    let edit = |request: &str, title: &str| json!({"request_id":request,"base_version":1,"title":title,"completed":false,"deadline":null,"plan":null});
    assert_eq!(
        call(
            &f,
            &s,
            &writer,
            "PUT",
            "/todos/task/details",
            Some(&edit("remote", "time-private-remote"))
        )
        .status,
        200
    );
    let conflict = app.request(
        &f,
        &s,
        "PUT",
        "/todos/task/details",
        Some(&edit("local-time", "time-private-local")),
    );
    assert_eq!(conflict.status, 409);
    assert_eq!(conflict.body["error"], "version_conflict");
    let data = |content: &str| json!({"title":"material-private-title","collection":"","tags":[],"links":[],"content":content,"url":null,"file":null});
    let remote_content = format!("{}material-private-tail", "摘要".repeat(100));
    post(
        &f,
        &s,
        &writer,
        "/materials/commands",
        json!({"request_id":"material-remote","material_id":"material-private-title","base_version":1,"operation":{"type":"replace","data":data(&remote_content)}}),
    );
    for n in 0..3 {
        let response = call(
            &f,
            &s,
            &writer,
            "POST",
            "/materials/commands",
            Some(
                &json!({"request_id":format!("material-conflict-{n}"),"material_id":"material-private-title","base_version":1,"operation":{"type":"replace","data":data("material-private-local")}}),
            ),
        );
        assert_eq!(response.status, 409);
    }
    let all = call(&f, &s, &writer, "GET", "/sync/conflicts", None);
    assert_eq!(all.body["conflicts"].as_array().unwrap().len(), 4);
    let foreign = all.body["conflicts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["entity_type"] == "material")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let own = app.request(&f, &s, "GET", "/sync/conflicts", None);
    assert_eq!(own.status, 200);
    assert_eq!(own.body["conflicts"].as_array().unwrap().len(), 1);
    assert_eq!(own.body["conflicts"][0]["entity_type"], "todo");
    assert_eq!(
        own.body["has_more"], false,
        "foreign conflicts cannot consume this page"
    );
    let own_id = own.body["conflicts"][0]["id"].as_str().unwrap();
    assert_eq!(
        app.request(&f, &s, "GET", &format!("/sync/conflicts/{own_id}"), None)
            .status,
        200
    );
    for (method, path, body) in [
        ("GET", format!("/sync/conflicts/{foreign}"), None),
        (
            "POST",
            format!("/sync/conflicts/{foreign}/decision"),
            Some(
                json!({"decision_id":"foreign-decision","expected_version":2,"action":"keep_remote","confirm":true}),
            ),
        ),
        (
            "POST",
            format!("/sync/conflicts/{foreign}/apply"),
            Some(json!({"decision_id":"foreign-decision"})),
        ),
        (
            "GET",
            "/sync/history/material/material-private-title?version=1".into(),
            None,
        ),
    ] {
        rejected(
            app.request(&f, &s, method, &path, body.as_ref()),
            "sync_scope_mismatch",
        );
    }
    let history = app.request(&f, &s, "GET", "/sync/history/todo/task?version=1", None);
    assert_eq!(history.status, 200);
    assert_eq!(history.body["snapshot"]["title"], "time-private-task");
    let search = app.request(&f, &s, "GET", "/search?q=private", None);
    assert_eq!(search.status, 200);
    assert!(!search.body["items"].as_array().unwrap().is_empty());
    assert!(
        search.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] == "todo")
    );
    rejected(
        app.request(&f, &s, "GET", "/search?kind=material", None),
        "sync_scope_mismatch",
    );
    let reference = app.request(
        &f,
        &s,
        "GET",
        "/references?kind=material&id=material-private-title",
        None,
    );
    assert_eq!(reference.status, 200);
    assert_eq!(reference.body["item"]["kind"], "material");
    assert!(reference.body["item"].get("data").is_none());
    assert!(reference.body["item"].get("content").is_none());
    let detail = reference.body["item"]["detail"].as_str().unwrap();
    assert!(detail.contains(&"摘要".repeat(80)));
    assert!(detail.ends_with('…'));
    assert!(detail.chars().count() < 200);
    assert!(!reference.body.to_string().contains("material-private-tail"));
    let decision = app.request(
        &f,
        &s,
        "POST",
        &format!("/sync/conflicts/{own_id}/decision"),
        Some(&json!({"decision_id":"time-keep","expected_version":2,"action":"keep_remote","confirm":true})),
    );
    assert_eq!(decision.status, 200, "{}", decision.body);
    assert_eq!(
        app.request(
            &f,
            &s,
            "POST",
            &format!("/sync/conflicts/{own_id}/apply"),
            Some(&json!({"decision_id":"time-keep"}))
        )
        .status,
        200
    );
    s.stop();
}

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

#[test]
fn module_sync_restored_server_requires_new_identity_generation_and_local_baseline() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut s = Server::start(&f);
    let writer = program_header(&f, &key_login(&f, &s, &key, None, true));
    todo(&f, &s, &writer, "retained-task");
    note(&f, &s, &writer, "private-note", "material-private-content");
    let login = module_login(&f, &s, &key, "time", None);
    let mut original = ModuleReplica::open(&f, &s, module_header(&f, &login), "time");
    original.sync(&f, &s, 1);
    let local_bytes = fs::read(&original.path).unwrap();
    let old_generation = f.generation();
    let artifact = f.directory.path().join("module-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "restored");
    let mut second = Server::start(&restored);
    assert_ne!(restored.generation(), old_generation);
    assert_eq!(original.page(&restored, &second, 200).status, 401);
    let old_client = module_login(
        &restored,
        &second,
        &key,
        "time",
        Some(login.body["client"].clone()),
    );
    assert_eq!(old_client.status, 409);
    assert_eq!(old_client.body["error"], "client_context_unavailable");
    let new_login = module_login(&restored, &second, &key, "time", None);
    let new_header = module_header(&restored, &new_login);
    assert_ne!(new_login.body["client"]["id"], login.body["client"]["id"]);
    let stale = request_text_generation(
        &restored,
        &second.address,
        Some(&new_header),
        "GET",
        "/sync/modules/time/changes?after=0&limit=200",
        None,
        Some(&old_generation),
    );
    assert_eq!(stale.status, 409);
    assert_eq!(stale.body["error"], "sync_generation_mismatch");
    let mut current = ModuleReplica::open(&restored, &second, new_header, "time");
    let write = json!({"request_id":"after-restore","id":"after-restore","base_version":0,"title":"Explicit post-recovery write"});
    let blocked = current.request(&restored, &second, "POST", "/todos", Some(&write));
    assert_eq!(blocked.status, 409);
    assert_eq!(blocked.body["error"], "baseline_required");
    current.sync(&restored, &second, 1);
    assert_eq!(current.records().len(), 1);
    assert!(current.records().contains_key("todo:retained-task"));
    assert!(
        !fs::read_to_string(&current.path)
            .unwrap()
            .contains("material-private-content")
    );
    assert_eq!(
        current
            .request(&restored, &second, "POST", "/todos", Some(&write))
            .status,
        200
    );
    assert_eq!(
        fs::read(&original.path).unwrap(),
        local_bytes,
        "old client state is not rebound to the new generation"
    );
    second.stop();
    s.stop();
}
