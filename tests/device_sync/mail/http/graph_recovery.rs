use super::*;

fn native_connect(f: &Fixture, s: &Server, h: &Path, peer: &MailProvider) {
    let response = call(
        f,
        s,
        h,
        "POST",
        "/mail/accounts/native-graph/oauth/start",
        Some(&json!({"return_to":"android_mail"})),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let url = reqwest::Url::parse(response.body["authorization_url"].as_str().unwrap()).unwrap();
    let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(
        request(
            f,
            peer.origin().trim_start_matches("http://"),
            None,
            "GET",
            &format!("{}?{}", url.path(), url.query().unwrap()),
            None
        )
        .status,
        302
    );
    let result = request(
        f,
        &s.address,
        None,
        "GET",
        &format!(
            "/mail/oauth/callback?state={}&code=isolated-code",
            query["state"]
        ),
        None,
    );
    assert_eq!(result.status, 303);
    assert!(
        result
            .headers
            .contains("location: dev.personalhub.mail://oauth/complete?authorization=complete")
    );
    assert!(!result.headers.contains(&query["state"]));
}
#[test]
fn mail_graph_native_reauthorization_delta_reset_and_real_source_operations() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let login = module_login(&f, &s, &key, "mail", None);
    let mut app = ModuleReplica::open(&f, &s, module_header(&f, &login), "mail");
    app.sync(&f, &s, 1);
    let h = &app.header;
    create_account(&f, &s, h, "native-graph", "graph", "graph");
    native_connect(&f, &s, h, &peer);
    peer.graph_expire_message();
    let result = operation(
        &f,
        &s,
        h,
        "graph-native-first",
        "native-graph",
        json!({"type":"sync"}),
    );
    assert_eq!(result["data"]["state"], "confirmed", "{result}");
    assert!(peer.refresh_count() >= 2);
    let id = source_object(&f, "native-graph", "g1");
    let current = object(&f, &s, h, "messages", &id);
    let read = operation(
        &f,
        &s,
        h,
        "graph-native-read",
        "native-graph",
        json!({"type":"set_read","message_id":id,"source_version":current["version"],"is_read":true}),
    );
    assert_eq!(read["data"]["state"], "confirmed", "{read}");
    let current = object(&f, &s, h, "messages", &id);
    assert_eq!(current["data"]["is_read"], true);
    let folder:String=f.connection().query_row("SELECT object_id FROM mail_remote_ids WHERE account_id='native-graph' AND kind='folder' AND remote_id='child'",[],|r|r.get(0)).unwrap();
    let moved = operation(
        &f,
        &s,
        h,
        "graph-native-move",
        "native-graph",
        json!({"type":"move","message_id":id,"source_version":current["version"],"folder_id":folder}),
    );
    assert_eq!(moved["data"]["state"], "confirmed", "{moved}");
    let current = object(&f, &s, h, "messages", &id);
    assert_eq!(current["data"]["remote_id"], "g1");
    assert_eq!(current["data"]["folder_ids"], json!([folder]));
    let deleted = operation(
        &f,
        &s,
        h,
        "graph-native-trash",
        "native-graph",
        json!({"type":"delete","message_id":id,"source_version":current["version"]}),
    );
    assert_eq!(deleted["data"]["state"], "confirmed", "{deleted}");
    let current = object(&f, &s, h, "messages", &id);
    assert_eq!(current["data"]["remote_missing"], false);
    peer.graph_delete("g2");
    peer.graph_expire_delta();
    let reset = operation(
        &f,
        &s,
        h,
        "graph-native-reset",
        "native-graph",
        json!({"type":"sync"}),
    );
    assert_eq!(reset["data"]["state"], "confirmed", "{reset}");
    assert_eq!(
        object(
            &f,
            &s,
            h,
            "messages",
            &source_object(&f, "native-graph", "g2")
        )["data"]["remote_missing"],
        true
    );
    assert_eq!(
        bytes(
            &f,
            current["data"]["attachments"][0]["blob"].as_str().unwrap()
        ),
        GRAPH_ATTACHMENT
    );
    let cursor_before = f.rows("SELECT cursor_json FROM mail_cursors ORDER BY account_id,scope");
    peer.graph_revoke();
    let revoked = operation(
        &f,
        &s,
        h,
        "graph-native-revoked",
        "native-graph",
        json!({"type":"sync"}),
    );
    assert_eq!(revoked["data"]["state"], "failed", "{revoked}");
    assert_eq!(
        f.rows("SELECT cursor_json FROM mail_cursors ORDER BY account_id,scope"),
        cursor_before
    );
    assert_eq!(
        object(&f, &s, h, "accounts", "native-graph")["data"]["status"],
        "expired"
    );
    native_connect(&f, &s, h, &peer);
    let recovered = operation(
        &f,
        &s,
        h,
        "graph-native-recovered",
        "native-graph",
        json!({"type":"sync"}),
    );
    assert_eq!(recovered["data"]["state"], "confirmed", "{recovered}");
    for mode in ["reply", "reply_all", "forward"] {
        let draft_id = format!("graph-{mode}-draft");
        let mut data = draft_data("native-graph", &format!("Graph {mode}"));
        data["mode"] = json!(mode);
        data["source_message_id"] = json!(source_object(&f, "native-graph", "g3"));
        data["cc"] = json!([{"name":"Copy","address":"copy@example.test"}]);
        data["bcc"] = json!([{"name":"Private","address":"private@example.test"}]);
        draft(&f, &s, h, &draft_id, data);
        let sent = operation(
            &f,
            &s,
            h,
            &format!("graph-{mode}-send"),
            "native-graph",
            json!({"type":"send","draft_id":draft_id,"draft_version":1,"retry_of":null,"duplicate_warning_ack":false}),
        );
        assert_eq!(sent["data"]["state"], "accepted", "{sent}");
    }
    assert_eq!(peer.send_count(), 3);
    let synced = operation(
        &f,
        &s,
        h,
        "graph-native-final",
        "native-graph",
        json!({"type":"sync"}),
    );
    assert_eq!(synced["data"]["state"], "confirmed", "{synced}");
    let remote = object(&f, &s, h, "operations", "graph-reply-send")["data"]["remote_ids"][0]
        .as_str()
        .unwrap()
        .to_owned();
    let sent = object(
        &f,
        &s,
        h,
        "messages",
        &source_object(&f, "native-graph", &remote),
    );
    assert_eq!(sent["data"]["bcc"][0]["address"], "private@example.test");
    app.sync(&f, &s, 1);
    assert_eq!(peer.send_count(), 3);
    peer.assert_clean();
    s.stop();
}
