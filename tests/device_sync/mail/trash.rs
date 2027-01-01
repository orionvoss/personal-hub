use super::*;

#[test]
fn local_trash_survives_incremental_and_full_provider_pulls() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let h = browser(&f, &s, &key);
    create_account(&f, &s, &h, "gmail", "gmail", "gmail");
    gmail::connect(&f, &s, &h, &peer, "gmail");
    create_account(&f, &s, &h, "graph", "graph", "graph");
    graph_connect(&f, &s, &h, &peer, "graph", json!({}));
    let sync = |stage: &str| {
        for account in ["gmail", "graph"] {
            let run = operation(&f, &s, &h, &format!("{stage}-{account}"), account);
            assert_eq!(run["state"], "complete", "{run}");
        }
    };
    sync("initial");
    let a = source_object(&f, "gmail", "gm1");
    let b = source_object(&f, "graph", "g1");
    let get = |path: &str| call(&f, &s, &h, "GET", path, None);
    let post = |key: &str, action: Value| batch(&f, &s, &h, key, action);
    let todo = json!({"request_id":"linked","id":"linked","base_version":0,"title":"keep me","completed":false});
    assert_eq!(call(&f, &s, &h, "POST", "/todos", Some(&todo)).status, 200);
    let mail = object(&f, &s, &h, "messages", &a);
    let local = json!({"read":true,"archived":false,"tags":["only-in-trash"],"links":[{"kind":"todo","id":"linked"}]});
    let mut saved = annotate(&f, &s, &h, &mail, local);
    let second = object(&f, &s, &h, "messages", &b);
    // Five multi-label Gmail messages and two Graph inbox messages. The
    // Graph child folder is a separate source, even under the inbox.
    let inbox = || {
        get("/mail/messages?inbox=true").body["items"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(inbox(), 7);
    let archive = json!({"type":"archive","items":[[a,saved["version"]],[b,second["version"]]]});
    let mut conflict = archive.clone();
    conflict["items"][1][1] = json!(999);
    assert_eq!(post("stale-archive", conflict).status, 409);
    assert_eq!(object(&f, &s, &h, "messages", &a), saved);
    let receipt = post("archive", archive.clone());
    assert_eq!(receipt.status, 200);
    assert_eq!(post("archive", archive).body, receipt.body);
    assert_eq!(inbox(), 5);
    assert_eq!(
        get("/mail/messages?archived=true").body["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    saved["data"]["local"]["archived"] = json!(true);
    saved = {
        let archived = object(&f, &s, &h, "messages", &a);
        assert_eq!(archived["data"], saved["data"]);
        archived
    };
    let archived = object(&f, &s, &h, "messages", &b);
    assert_eq!(
        post(
            "unarchive",
            json!({"type":"unarchive","items":[[b,archived["version"]]]})
        )
        .status,
        200
    );
    assert_eq!(inbox(), 6);
    let restored = object(&f, &s, &h, "messages", &b);
    assert_eq!(restored["data"], second["data"]);
    let av = saved["version"].as_i64().unwrap();
    let bv = restored["version"].as_i64().unwrap();
    let both = |n: i64| json!([[a, av + n], [b, bv + n]]);
    let stale = json!({"type":"trash","items":[[a,av],[b,999]]});
    assert_eq!(post("conflict", stale).status, 409);
    assert_eq!(object(&f, &s, &h, "messages", &a), saved);
    let action = json!({"type":"trash","items":both(0)});
    let result = post("move", action.clone());
    assert_eq!(result.status, 200, "{}", result.body);
    assert_eq!(post("move", action).body, result.body);
    assert_eq!(
        post(
            "trashed-archive",
            json!({"type":"unarchive","items":both(1)})
        )
        .status,
        409
    );
    assert_eq!(
        post("move", json!({"type":"restore","items":both(1)})).status,
        409
    );
    for path in [
        "/mail/messages?archived=true&tag=only-in-trash",
        "/search?kind=mail&q=only-in-trash",
    ] {
        let r = get(path);
        assert_eq!(r.status, 200);
        assert_eq!(r.body["items"], json!([]));
    }
    assert_eq!(get(&format!("/mail/objects/{a}")).status, 404);
    assert_eq!(get(&format!("/mail/messages/{a}/content")).status, 404);
    assert_eq!(
        get(&format!("/mail/messages/{a}/content?trash=true")).status,
        200
    );
    let attachment = format!(
        "/mail/blobs/{}",
        second["data"]["attachments"][0]["blob"].as_str().unwrap()
    );
    assert_eq!(get(&attachment).bytes, GRAPH_ATTACHMENT);
    peer.gmail_labels("gm1", vec!["TRASH"]);
    sync("incremental");
    let trash = get("/mail/messages?trash=true");
    assert_eq!(trash.body["items"].as_array().unwrap().len(), 2);
    assert_eq!(
        post("restore", json!({"type":"restore","items":both(1)})).status,
        200
    );
    assert_eq!(object(&f, &s, &h, "messages", &a)["data"], saved["data"]);
    let moved = post("again", json!({"type":"trash","items":both(2)}));
    assert_eq!(moved.status, 200);
    assert_eq!(
        post(
            "unsafe",
            json!({"type":"purge","items":both(3),"confirm":false})
        )
        .status,
        400
    );
    let scope = json!({"type":"empty","account_id":"gmail","messages":1,"through":moved.body["sequence"],"confirm":true});
    let mut outdated = scope.clone();
    outdated["through"] = result.body["sequence"].clone();
    assert_eq!(post("stale-scope", outdated).status, 409);
    assert_eq!(post("empty", scope).status, 200);
    assert_eq!(get("/mail/messages?trash=true").body["items"][0]["id"], b);
    assert_eq!(
        post(
            "purge",
            json!({"type":"purge","items":[[b,bv+3]],"confirm":true})
        )
        .status,
        200
    );
    sync("deleted");
    peer.gmail_expire_history();
    peer.graph_expire_delta();
    sync("reconcile");
    assert_eq!(get("/mail/messages?trash=true").body["items"], json!([]));
    for id in [&a, &b] {
        assert_eq!(get(&format!("/mail/objects/{id}")).status, 404);
        assert!(
            f.connection()
                .query_row(
                    "SELECT deleted AND data IS NULL FROM mail_objects WHERE id=?1",
                    [id],
                    |r| r.get::<_, bool>(0)
                )
                .unwrap()
        );
    }
    assert_eq!(get("/todos/linked").body["todo"]["title"], "keep me");
    assert!(!format!("{:?}", mail_rows(&f)).contains("only-in-trash"));
    peer.assert_clean();
    s.stop();
    backup_ok(&f, "create", &f.db, Some(&f.directory.path().join("trash")));
    check_pruned_backup(&f);
}
