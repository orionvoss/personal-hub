use super::*;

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
        &format!("X-Personal-Hub-Login: 1\nOrigin: http://{}\n", s.address),
    );
    let browser = call(
        &f,
        &s,
        &browser_login,
        "POST",
        "/auth/login",
        Some(&json!({"access_key":key,"program":false,"sync_scope":"time"})),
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
    rejected(
        call(
            &f,
            &s,
            &bare,
            "GET",
            "/sync/modules/time/changes?after=0&limit=2",
            None,
        ),
        "module_sync_protocol_upgrade_required",
    );
    for suffix in [
        "X-Personal-Hub-Module-Sync-Protocol: 1\n",
        "X-Personal-Hub-Module-Sync-Protocol: 2\nX-Personal-Hub-Module-Sync-Protocol: 2\n",
    ] {
        let bad = f.header(
            &format!(
                "bad-module-{}.headers",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ),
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
    rejected(pull(&f, &s, &h, 0, 2), "module_sync_required");
    rejected(
        call(&f, &s, &h, "POST", "/sync/ack", Some(&json!({"cursor":0}))),
        "module_sync_required",
    );
    rejected(
        push(&f, &s, &h, &put("not-global", "record", 0, "forbidden")),
        "module_sync_required",
    );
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
        &(fs::read_to_string(&all).unwrap() + "X-Personal-Hub-Module-Sync-Protocol: 2\n"),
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
    rejected(
        app.request(&f, &s, "GET", &format!("/sync/conflicts/{foreign}"), None),
        "sync_scope_mismatch",
    );
    rejected(app.request(&f, &s, "POST", &format!("/sync/conflicts/{foreign}/decision"), Some(&json!({"decision_id":"foreign-decision","expected_version":2,"action":"keep_remote","confirm":true}))), "sync_scope_mismatch");
    rejected(
        app.request(
            &f,
            &s,
            "POST",
            &format!("/sync/conflicts/{foreign}/apply"),
            Some(&json!({"decision_id":"foreign-decision"})),
        ),
        "sync_scope_mismatch",
    );
    rejected(
        app.request(
            &f,
            &s,
            "GET",
            "/sync/history/material/material-private-title?version=1",
            None,
        ),
        "sync_scope_mismatch",
    );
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
    let decision = app.request(&f, &s, "POST", &format!("/sync/conflicts/{own_id}/decision"), Some(&json!({"decision_id":"time-keep","expected_version":2,"action":"keep_remote","confirm":true})));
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
