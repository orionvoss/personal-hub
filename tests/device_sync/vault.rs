use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use crypto::{open_item, random_bytes, unlock_header};

mod crypto {
    use openssl::{
        base64::{decode_block, encode_block},
        hash::MessageDigest,
        pkcs5::pbkdf2_hmac,
        rand::rand_bytes,
        symm::{Cipher, decrypt_aead, encrypt_aead},
    };
    use serde_json::{Value, json};

    const VAULT_ID: &str = "fixture-vault";
    const KEY_ID: &str = "fixture-data-key";

    pub(super) fn random_bytes<const N: usize>() -> [u8; N] {
        let mut bytes = [0; N];
        rand_bytes(&mut bytes).unwrap();
        bytes
    }

    fn seal(key: &[u8], iv: &[u8], aad: &Value, plaintext: &[u8]) -> String {
        let mut tag = [0; 16];
        let mut ciphertext = encrypt_aead(
            Cipher::aes_256_gcm(),
            key,
            Some(iv),
            aad.to_string().as_bytes(),
            plaintext,
            &mut tag,
        )
        .unwrap();
        ciphertext.extend(tag);
        encode_block(&ciphertext)
    }

    fn unseal(
        key: &[u8],
        data: &Value,
        aad: &Value,
    ) -> Result<Vec<u8>, openssl::error::ErrorStack> {
        let bytes = decode_block(data["ciphertext"].as_str().unwrap()).unwrap();
        let iv = decode_block(data["iv"].as_str().unwrap()).unwrap();
        let (ciphertext, tag) = bytes.split_at(bytes.len() - 16);
        decrypt_aead(
            Cipher::aes_256_gcm(),
            key,
            Some(&iv),
            aad.to_string().as_bytes(),
            ciphertext,
            tag,
        )
    }

    pub(super) fn header_data(password: &str, key: &[u8]) -> Value {
        let salt = random_bytes::<16>();
        let iv = random_bytes::<12>();
        let mut kek = [0; 32];
        pbkdf2_hmac(
            password.as_bytes(),
            &salt,
            600_000,
            MessageDigest::sha256(),
            &mut kek,
        )
        .unwrap();
        let salt = encode_block(&salt);
        let aad = json!([
            "personal-hub-vault-wrap",
            1,
            VAULT_ID,
            KEY_ID,
            "PBKDF2",
            "SHA-256",
            600000,
            salt
        ]);
        json!({"format":1,"vault_id":VAULT_ID,"key_id":KEY_ID,
            "kdf":{"name":"PBKDF2","hash":"SHA-256","iterations":600000,"salt":salt},
            "wrap":{"iv":encode_block(&iv),"ciphertext":seal(&kek,&iv,&aad,key)}})
    }

    pub(super) fn unlock_header(
        data: &Value,
        password: &str,
    ) -> Result<Vec<u8>, openssl::error::ErrorStack> {
        let salt = decode_block(data["kdf"]["salt"].as_str().unwrap()).unwrap();
        let mut kek = [0; 32];
        pbkdf2_hmac(
            password.as_bytes(),
            &salt,
            600_000,
            MessageDigest::sha256(),
            &mut kek,
        )
        .unwrap();
        let aad = json!([
            "personal-hub-vault-wrap",
            1,
            data["vault_id"],
            data["key_id"],
            "PBKDF2",
            "SHA-256",
            600000,
            data["kdf"]["salt"]
        ]);
        unseal(&kek, &data["wrap"], &aad)
    }

    pub(super) fn item_data(key: &[u8], id: &str, revision: &str, plaintext: &Value) -> Value {
        let iv = random_bytes::<12>();
        let aad = json!(["personal-hub-vault-item", 1, VAULT_ID, KEY_ID, id, revision]);
        json!({"format":1,"vault_id":VAULT_ID,"key_id":KEY_ID,"revision_id":revision,
            "iv":encode_block(&iv),"ciphertext":seal(key,&iv,&aad,plaintext.to_string().as_bytes())})
    }

    pub(super) fn open_item(key: &[u8], id: &str, data: &Value) -> Value {
        let aad = json!([
            "personal-hub-vault-item",
            1,
            data["vault_id"],
            data["key_id"],
            id,
            data["revision_id"]
        ]);
        serde_json::from_slice(&unseal(key, data, &aad).unwrap()).unwrap()
    }
}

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

const ITEM_ID: &str = "fixture-entry";
const OLD_PASSWORD: &str = "simulated old backup master phrase";
const NEW_PASSWORD: &str = "simulated new backup master phrase";

fn object_data(connection: &Connection, id: &str) -> Value {
    let raw: String = connection
        .query_row("SELECT data FROM vault_objects WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .unwrap();
    serde_json::from_str(&raw).unwrap()
}

fn vault_bytes(connection: &Connection) -> Vec<Vec<String>> {
    sql_snapshot(
        connection,
        &[
            "SELECT json_array(id,kind,version,deleted,data) FROM vault_objects ORDER BY id",
            "SELECT json_array(sequence,device_id,vault_id,version,deleted,vault_data) FROM sync_changes WHERE entity_type='vault' ORDER BY sequence",
            "SELECT json_array(device_id,request_id,request_json,response_status,response_json,reference_sequence) FROM vault_requests ORDER BY device_id,request_id",
            "SELECT json_array(id,client_id,entity_type,entity_id,request_id,generation,base_version,base_json,request_json,local_json,remote_json,reason,resolved) FROM sync_conflicts WHERE entity_type='vault' ORDER BY id",
            "SELECT json_array(id,conflict_id,client_id,generation,decision_json,result_status,result_json) FROM sync_decisions WHERE conflict_id IN(SELECT id FROM sync_conflicts WHERE entity_type='vault') ORDER BY client_id,id",
        ],
    )
}

#[test]
fn vault_backup_preserves_real_ciphertext_history_and_rejects_inconsistent_metadata() {
    let fixture = Fixture::new();
    let header = fixture.add("vault-backup-client");
    let mut server = Server::start(&fixture);
    let key = random_bytes::<32>();
    let original_header = crypto::header_data(OLD_PASSWORD, &key);
    let original_plaintext = json!({"title":"simulated backup secret title","password":"fixture-secret-value-not-for-production","tags":["fixture"]});
    let first_item = crypto::item_data(&key, ITEM_ID, "revision-one", &original_plaintext);
    let initialize =
        json!({"request_id":"vault-initialize","base_version":0,"data":original_header});
    assert_eq!(
        call(
            &fixture,
            &server,
            &header,
            "POST",
            "/vault/header",
            Some(&initialize)
        )
        .status,
        200
    );
    let create =
        json!({"request_id":"vault-create","id":ITEM_ID,"base_version":0,"data":first_item});
    assert_eq!(
        call(
            &fixture,
            &server,
            &header,
            "POST",
            "/vault/items",
            Some(&create)
        )
        .status,
        200
    );
    let original_backup = fixture.directory.path().join("before-rewrap");
    backup_ok(&fixture, "create", &fixture.db, Some(&original_backup));

    let new_header = crypto::header_data(NEW_PASSWORD, &key);
    assert_eq!(
        call(
            &fixture,
            &server,
            &header,
            "PUT",
            "/vault/header",
            Some(&json!({"request_id":"vault-rewrap","base_version":1,"data":new_header}))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &fixture,
            &server,
            &header,
            "PUT",
            "/vault/header",
            Some(
                &json!({"request_id":"vault-header-stale","base_version":1,"data":original_header})
            )
        )
        .status,
        409
    );
    let conflict_id: String = fixture
        .connection()
        .query_row(
            "SELECT id FROM sync_conflicts WHERE request_id='vault-header-stale'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let final_header = crypto::header_data(NEW_PASSWORD, &key);
    let decision = json!({"decision_id":"vault-header-decision","expected_version":2,"action":"submit","confirm":true,
        "command":{"request_id":"vault-header-decision","vault_object_id":"vault-header","base_version":2,
            "operation":{"type":"rewrap","data":final_header}}});
    assert_eq!(
        call(
            &fixture,
            &server,
            &header,
            "POST",
            &format!("/vault/conflicts/{conflict_id}/decision"),
            Some(&decision)
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &fixture,
            &server,
            &header,
            "POST",
            &format!("/vault/conflicts/{conflict_id}/apply"),
            Some(&json!({"decision_id":"vault-header-decision"}))
        )
        .status,
        200
    );
    let mut changed_plaintext = original_plaintext.clone();
    changed_plaintext["password"] = json!("fixture-secret-after-rewrap");
    let second_item = crypto::item_data(&key, ITEM_ID, "revision-two", &changed_plaintext);
    let update = json!({"request_id":"vault-update","base_version":1,"data":second_item});
    let updated = call(
        &fixture,
        &server,
        &header,
        "PUT",
        &format!("/vault/items/{ITEM_ID}"),
        Some(&update),
    );
    assert_eq!(updated.status, 200);
    assert_eq!(
        call(
            &fixture,
            &server,
            &header,
            "PUT",
            &format!("/vault/items/{ITEM_ID}"),
            Some(&update)
        )
        .body,
        updated.body
    );
    assert_eq!(
        call(
            &fixture,
            &server,
            &header,
            "PUT",
            &format!("/vault/items/{ITEM_ID}"),
            Some(&json!({"request_id":"vault-stale","base_version":1,"data":first_item}))
        )
        .status,
        409
    );
    let removed = crypto::item_data(
        &key,
        "removed-entry",
        "removed-revision",
        &json!({"password":"removed simulated secret"}),
    );
    assert_eq!(
        call(
            &fixture,
            &server,
            &header,
            "POST",
            "/vault/items",
            Some(&json!({"request_id":"vault-create-removed","id":"removed-entry","base_version":0,"data":removed}))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &fixture,
            &server,
            &header,
            "DELETE",
            "/vault/items/removed-entry",
            Some(&json!({"request_id":"vault-delete","base_version":1}))
        )
        .status,
        200
    );
    let before = vault_bytes(&fixture.connection());
    let artifact = fixture.directory.path().join("with-ciphertext");
    backup_ok(&fixture, "create", &fixture.db, Some(&artifact));
    backup_ok(&fixture, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "restored-ciphertext");
    assert_eq!(restored.count("PRAGMA user_version"), SCHEMA_VERSION);
    assert_eq!(vault_bytes(&restored.connection()), before);
    let restored_header = object_data(&restored.connection(), "vault-header");
    let restored_item = object_data(&restored.connection(), ITEM_ID);
    let restored_key = unlock_header(&restored_header, NEW_PASSWORD).unwrap();
    assert_eq!(restored_key, key);
    assert_eq!(
        open_item(&restored_key, ITEM_ID, &restored_item),
        changed_plaintext
    );
    assert!(unlock_header(&restored_header, OLD_PASSWORD).is_err());
    let old_snapshot = read_snapshot(&original_backup.join("database.sqlite3"));
    let old_header = object_data(&old_snapshot, "vault-header");
    let old_key = unlock_header(&old_header, OLD_PASSWORD).unwrap();
    assert_eq!(
        open_item(&old_key, ITEM_ID, &object_data(&old_snapshot, ITEM_ID)),
        original_plaintext
    );
    assert!(unlock_header(&old_header, NEW_PASSWORD).is_err());
    // Rewrapping preserves the DEK: old password plus old wrap is not revoked.
    assert_eq!(
        open_item(&old_key, ITEM_ID, &restored_item),
        changed_plaintext
    );
    old_snapshot.close().unwrap();
    let bytes = fs::read(artifact.join("database.sqlite3")).unwrap();
    let log = fs::read(&server.log).unwrap();
    for secret in [
        OLD_PASSWORD,
        NEW_PASSWORD,
        "fixture-secret-value-not-for-production",
        "fixture-secret-after-rewrap",
        "simulated backup secret title",
    ] {
        assert!(
            !bytes
                .windows(secret.len())
                .any(|window| window == secret.as_bytes())
        );
        assert!(
            !log.windows(secret.len())
                .any(|window| window == secret.as_bytes())
        );
    }
    server.stop();

    // Rehashing deliberately damaged private copies exercises semantic validation,
    // not merely the outer checksum. The server cannot authenticate a GCM tag.
    assert_corruptions_rejected(
        &fixture,
        &original_backup,
        &[
            (
                "envelope",
                "UPDATE vault_objects SET data=json_set(data,'$.iv','not-base64') WHERE id='fixture-entry';",
            ),
            (
                "identity",
                "UPDATE vault_objects SET data=replace(data,'\"vault_id\":\"fixture-vault\"','\"vault_id\":\"other-vault\"') WHERE id='fixture-entry'; UPDATE sync_changes SET vault_data=replace(vault_data,'\"vault_id\":\"fixture-vault\"','\"vault_id\":\"other-vault\"') WHERE vault_id='fixture-entry'; UPDATE vault_requests SET request_json=replace(request_json,'\"vault_id\":\"fixture-vault\"','\"vault_id\":\"other-vault\"'),response_json=replace(response_json,'\"vault_id\":\"fixture-vault\"','\"vault_id\":\"other-vault\"') WHERE request_id='vault-create';",
            ),
            (
                "receipt",
                "DELETE FROM vault_requests WHERE request_id='vault-create';",
            ),
            (
                "reference",
                "UPDATE vault_requests SET reference_sequence=0 WHERE request_id='vault-create';",
            ),
        ],
    );
    assert_no_pending(&fixture);
    println!(
        "PASS vault backup: actual AES-GCM data and both wraps retained; exact requests/history/tombstones; malformed envelope, foreign vault, missing receipt and false reference rejected without output publication"
    );
}
