use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

// Deliberately structural ciphertext: the server validates envelopes, not AEAD.
// Real encryption and authentication are covered by vault_backup and browser tests.
fn header_data() -> Value {
    json!({"format":1,"vault_id":"http-vault","key_id":"http-key",
        "kdf":{"name":"PBKDF2","hash":"SHA-256","iterations":600000,"salt":STANDARD.encode([1u8;16])},
        "wrap":{"iv":STANDARD.encode([2u8;12]),"ciphertext":STANDARD.encode([3u8;48])}})
}
fn item_data(revision: &str, byte: u8, size: usize) -> Value {
    json!({"format":1,"vault_id":"http-vault","key_id":"http-key","revision_id":revision,
        "iv":STANDARD.encode([byte;12]),"ciphertext":STANDARD.encode(vec![byte;size])})
}
fn conflict_for(f: &Fixture, s: &Server, h: &Path, request: &str) -> String {
    let list = call(f, s, h, "GET", "/sync/conflicts", None);
    assert_eq!(list.status, 200);
    list.body["conflicts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["request_id"] == request)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn vault_http_bounded_ciphertext_independent_changes_and_dedicated_conflicts() {
    let f = Fixture::new();
    let left = f.add("vault-left");
    let right = f.add("vault-right");
    let mut server = Server::start(&f);
    let initialize = json!({"request_id":"initialize-left","base_version":0,"data":header_data()});
    let head = call(
        &f,
        &server,
        &left,
        "POST",
        "/vault/header",
        Some(&initialize),
    );
    assert_eq!(head.status, 200);
    let mut competitor = initialize.clone();
    competitor["request_id"] = json!("initialize-right");
    competitor["data"]["vault_id"] = json!("losing-vault");
    let lost = call(
        &f,
        &server,
        &right,
        "POST",
        "/vault/header",
        Some(&competitor),
    );
    assert_eq!(lost.status, 409);
    assert_eq!(lost.body["error"], "version_conflict");
    assert_eq!(lost.body["current"], head.body["vault"]);
    assert_eq!(
        f.count("SELECT count(*) FROM vault_objects WHERE kind='header'"),
        1
    );

    let large = item_data("a-one", 4, 65_552);
    let create_a = json!({"request_id":"create-a","id":"entry-a","base_version":0,"data":large});
    assert!(create_a.to_string().len() > 32 * 1024 && create_a.to_string().len() < 128 * 1024);
    let first = call(&f, &server, &left, "POST", "/vault/items", Some(&create_a));
    assert_eq!(first.status, 200);
    assert_eq!(first.body["vault"]["data"], large);
    assert_eq!(
        call(&f, &server, &left, "POST", "/vault/items", Some(&create_a)).body,
        first.body
    );
    assert_eq!(call(&f,&server,&right,"POST","/vault/items",Some(&json!({"request_id":"create-b","id":"entry-b","base_version":0,"data":item_data("b-one",5,32)}))).status,200);

    let mut malformed = item_data("bad-encoding", 6, 32);
    let noncanonical = malformed["ciphertext"]
        .as_str()
        .unwrap()
        .trim_end_matches('=')
        .to_owned();
    malformed["ciphertext"] = json!(noncanonical);
    let rejected = call(
        &f,
        &server,
        &left,
        "POST",
        "/vault/items",
        Some(&json!({"request_id":"bad-base64","id":"invalid","base_version":0,"data":malformed})),
    );
    assert_eq!(rejected.status, 400);
    assert_eq!(rejected.body["error"], "invalid_vault_mutation");
    let mut plaintext = item_data("bad-plaintext", 6, 32);
    plaintext["title"] = json!("this field must be encrypted");
    let rejected = call(
        &f,
        &server,
        &left,
        "POST",
        "/vault/items",
        Some(
            &json!({"request_id":"bad-plaintext","id":"invalid","base_version":0,"data":plaintext}),
        ),
    );
    assert_eq!(rejected.status, 400);
    assert_eq!(rejected.body["error"], "invalid_json");
    assert_eq!(f.count("SELECT count(*) FROM vault_objects"), 3);
    // Padding makes otherwise-valid JSON exceed each route's extraction limit.
    let ordinary = format!(
        "{}{}",
        put("too-large", "ordinary", 0, "short valid content"),
        " ".repeat(40 * 1024)
    );
    let rejected = request_text(
        &f,
        &server.address,
        Some(&left),
        "POST",
        "/sync/push",
        Some(&ordinary),
    );
    assert_eq!(rejected.status, 400);
    assert_eq!(rejected.body["error"], "invalid_json");
    let oversized = format!("{}{}", create_a, " ".repeat(128 * 1024));
    let rejected = request_text(
        &f,
        &server.address,
        Some(&left),
        "POST",
        "/vault/items",
        Some(&oversized),
    );
    assert_eq!(rejected.status, 400);
    assert_eq!(rejected.body["error"], "invalid_json");

    let mut replica_left = Terminal::new(&f, &server, left.clone());
    let mut replica_right = Terminal::new(&f, &server, right.clone());
    replica_left.sync(&f, &server);
    replica_right.sync(&f, &server);
    let left_change = item_data("a-two", 7, 32);
    let right_change = item_data("b-two", 8, 32);
    assert_eq!(
        call(
            &f,
            &server,
            &left,
            "PUT",
            "/vault/items/entry-a",
            Some(&json!({"request_id":"left-a","base_version":1,"data":left_change}))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &server,
            &right,
            "PUT",
            "/vault/items/entry-b",
            Some(&json!({"request_id":"right-b","base_version":1,"data":right_change}))
        )
        .status,
        200
    );
    replica_left.sync(&f, &server);
    replica_right.sync(&f, &server);
    assert_eq!(replica_left.state, replica_right.state);
    assert_eq!(
        replica_left.state[&("vault".into(), "entry-a".into())]["data"],
        left_change
    );
    assert_eq!(
        replica_left.state[&("vault".into(), "entry-b".into())]["data"],
        right_change
    );
    let local = item_data("a-local", 9, 32);
    assert_eq!(
        call(
            &f,
            &server,
            &right,
            "PUT",
            "/vault/items/entry-a",
            Some(&json!({"request_id":"stale-a","base_version":1,"data":local}))
        )
        .body["error"],
        "version_conflict"
    );
    let conflict = conflict_for(&f, &server, &right, "stale-a");
    let ordinary_detail = call(
        &f,
        &server,
        &right,
        "GET",
        &format!("/sync/conflicts/{conflict}"),
        None,
    );
    assert_eq!(ordinary_detail.body["conflict"]["browser_required"], true);
    assert!(!ordinary_detail.body.to_string().contains("ciphertext"));
    let dedicated = call(
        &f,
        &server,
        &right,
        "GET",
        &format!("/vault/conflicts/{conflict}"),
        None,
    );
    assert_eq!(dedicated.body["conflict"]["base"]["data"], large);
    assert_eq!(dedicated.body["conflict"]["local"]["data"], local);
    assert_eq!(dedicated.body["conflict"]["current"]["data"], left_change);
    let refused = call(
        &f,
        &server,
        &right,
        "POST",
        &format!("/sync/conflicts/{conflict}/decision"),
        Some(
            &json!({"decision_id":"not-permitted","expected_version":2,"action":"keep_remote","confirm":true}),
        ),
    );
    assert_eq!(refused.body["error"], "vault_browser_required");
    assert_eq!(f.count("SELECT count(*) FROM sync_decisions"), 0);
    let merged = item_data("a-merged", 10, 65_552);
    let decision = json!({"decision_id":"merge-a","expected_version":2,"action":"submit","confirm":true,"command":{"request_id":"merge-a","vault_object_id":"entry-a","base_version":2,"operation":{"type":"put","data":merged}}});
    assert!(decision.to_string().len() > 32 * 1024);
    assert_eq!(
        call(
            &f,
            &server,
            &right,
            "POST",
            &format!("/vault/conflicts/{conflict}/decision"),
            Some(&decision)
        )
        .status,
        200
    );
    let apply = json!({"decision_id":"merge-a"});
    assert_eq!(
        call(
            &f,
            &server,
            &right,
            "POST",
            &format!("/sync/conflicts/{conflict}/apply"),
            Some(&apply)
        )
        .body["error"],
        "vault_browser_required"
    );
    let applied = call(
        &f,
        &server,
        &right,
        "POST",
        &format!("/vault/conflicts/{conflict}/apply"),
        Some(&apply),
    );
    assert_eq!(applied.status, 200);
    assert_eq!(applied.body["result"]["vault"]["version"], 3);
    assert_eq!(applied.body["result"]["vault"]["data"], merged);
    assert_eq!(
        call(
            &f,
            &server,
            &right,
            "POST",
            &format!("/vault/conflicts/{conflict}/apply"),
            Some(&apply)
        )
        .body,
        applied.body
    );

    assert_eq!(
        call(
            &f,
            &server,
            &left,
            "DELETE",
            "/vault/items/entry-a",
            Some(&json!({"request_id":"delete-a","base_version":3}))
        )
        .status,
        200
    );
    let recreate_local = item_data("a-after-delete", 11, 32);
    assert_eq!(
        call(
            &f,
            &server,
            &right,
            "PUT",
            "/vault/items/entry-a",
            Some(&json!({"request_id":"after-delete","base_version":3,"data":recreate_local}))
        )
        .body["error"],
        "vault_item_deleted"
    );
    let deleted_conflict = conflict_for(&f, &server, &right, "after-delete");
    let mut recreate = json!({"decision_id":"recreate-a","expected_version":4,"action":"recreate","confirm":true,"command":{"request_id":"recreate-a","vault_object_id":"entry-recreated","base_version":0,"operation":{"type":"put","data":recreate_local}}});
    assert_eq!(
        call(
            &f,
            &server,
            &right,
            "POST",
            &format!("/vault/conflicts/{deleted_conflict}/decision"),
            Some(&recreate)
        )
        .body["error"],
        "vault_reencrypt_required"
    );
    recreate["command"]["operation"]["data"] = merged.clone();
    assert_eq!(
        call(
            &f,
            &server,
            &right,
            "POST",
            &format!("/vault/conflicts/{deleted_conflict}/decision"),
            Some(&recreate)
        )
        .body["error"],
        "vault_reencrypt_required"
    );
    let reencrypted = item_data("a-new-id", 12, 32);
    recreate["command"]["operation"]["data"] = reencrypted.clone();
    assert_eq!(
        call(
            &f,
            &server,
            &right,
            "POST",
            &format!("/vault/conflicts/{deleted_conflict}/decision"),
            Some(&recreate)
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &server,
            &right,
            "POST",
            &format!("/vault/conflicts/{deleted_conflict}/apply"),
            Some(&json!({"decision_id":"recreate-a"}))
        )
        .body["result"]["vault"]["data"],
        reencrypted
    );
    assert_eq!(
        call(&f, &server, &right, "GET", "/vault/items/entry-a", None).body["vault"]["deleted"],
        true
    );
    let status = call(&f, &server, &right, "GET", "/vault/status", None);
    assert_eq!(status.body["item_count"], 2);
    assert_eq!(status.body["lock_state"], "unknown");
    f.assert_no_credentials_in_logs(&server.log, &[&left, &right]);
    server.stop();
}
