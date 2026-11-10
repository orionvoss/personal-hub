use super::*;
use openssl::{
    base64::{decode_block, encode_block},
    hash::MessageDigest,
    pkcs5::pbkdf2_hmac,
    rand::rand_bytes,
    symm::{Cipher, decrypt_aead, encrypt_aead},
};

const VAULT_ID: &str = "fixture-vault";
const KEY_ID: &str = "fixture-data-key";
const ITEM_ID: &str = "fixture-entry";
const OLD_PASSWORD: &str = "simulated old backup master phrase";
const NEW_PASSWORD: &str = "simulated new backup master phrase";

fn random_bytes<const N: usize>() -> [u8; N] {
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

fn unseal(key: &[u8], data: &Value, aad: &Value) -> Result<Vec<u8>, openssl::error::ErrorStack> {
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

fn header_data(password: &str, key: &[u8]) -> Value {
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

fn unlock_header(data: &Value, password: &str) -> Result<Vec<u8>, openssl::error::ErrorStack> {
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

fn item_data(key: &[u8], id: &str, revision: &str, plaintext: &Value) -> Value {
    let iv = random_bytes::<12>();
    let aad = json!(["personal-hub-vault-item", 1, VAULT_ID, KEY_ID, id, revision]);
    json!({"format":1,"vault_id":VAULT_ID,"key_id":KEY_ID,"revision_id":revision,
        "iv":encode_block(&iv),"ciphertext":seal(key,&iv,&aad,plaintext.to_string().as_bytes())})
}

fn open_item(key: &[u8], id: &str, data: &Value) -> Value {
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

fn vault_call(
    f: &Fixture,
    s: &Server,
    header: &Path,
    method: &str,
    path: &str,
    body: &Value,
) -> Response {
    request_headers(
        f,
        &s.address,
        Some(header),
        method,
        path,
        Some(&body.to_string()),
        (Some(&f.generation()), Some("13")),
    )
}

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
    assert_eq!(
        push(
            &fixture,
            &server,
            &header,
            &put("ordinary-first", "ordinary", 0, "other module reference")
        )
        .status,
        200
    );
    let key = random_bytes::<32>();
    let original_header = header_data(OLD_PASSWORD, &key);
    let original_plaintext = json!({"title":"simulated backup secret title","password":"fixture-secret-value-not-for-production","tags":["fixture"]});
    let first_item = item_data(&key, ITEM_ID, "revision-one", &original_plaintext);
    let initialize =
        json!({"request_id":"vault-initialize","base_version":0,"data":original_header});
    assert_eq!(
        vault_call(
            &fixture,
            &server,
            &header,
            "POST",
            "/vault/header",
            &initialize
        )
        .status,
        200
    );
    let create =
        json!({"request_id":"vault-create","id":ITEM_ID,"base_version":0,"data":first_item});
    assert_eq!(
        vault_call(&fixture, &server, &header, "POST", "/vault/items", &create).status,
        200
    );
    let original_backup = fixture.directory.path().join("before-rewrap");
    backup_ok(&fixture, "create", &fixture.db, Some(&original_backup));

    let new_header = header_data(NEW_PASSWORD, &key);
    assert_eq!(
        vault_call(
            &fixture,
            &server,
            &header,
            "PUT",
            "/vault/header",
            &json!({"request_id":"vault-rewrap","base_version":1,"data":new_header})
        )
        .status,
        200
    );
    assert_eq!(
        vault_call(
            &fixture,
            &server,
            &header,
            "PUT",
            "/vault/header",
            &json!({"request_id":"vault-header-stale","base_version":1,"data":original_header})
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
    let final_header = header_data(NEW_PASSWORD, &key);
    let decision = json!({"decision_id":"vault-header-decision","expected_version":2,"action":"submit","confirm":true,
        "command":{"request_id":"vault-header-decision","vault_object_id":"vault-header","base_version":2,
            "operation":{"type":"rewrap","data":final_header}}});
    assert_eq!(
        vault_call(
            &fixture,
            &server,
            &header,
            "POST",
            &format!("/vault/conflicts/{conflict_id}/decision"),
            &decision
        )
        .status,
        200
    );
    assert_eq!(
        vault_call(
            &fixture,
            &server,
            &header,
            "POST",
            &format!("/vault/conflicts/{conflict_id}/apply"),
            &json!({"decision_id":"vault-header-decision"})
        )
        .status,
        200
    );
    let mut changed_plaintext = original_plaintext.clone();
    changed_plaintext["password"] = json!("fixture-secret-after-rewrap");
    let second_item = item_data(&key, ITEM_ID, "revision-two", &changed_plaintext);
    let update = json!({"request_id":"vault-update","base_version":1,"data":second_item});
    let updated = vault_call(
        &fixture,
        &server,
        &header,
        "PUT",
        &format!("/vault/items/{ITEM_ID}"),
        &update,
    );
    assert_eq!(updated.status, 200);
    assert_eq!(
        vault_call(
            &fixture,
            &server,
            &header,
            "PUT",
            &format!("/vault/items/{ITEM_ID}"),
            &update
        )
        .body,
        updated.body
    );
    assert_eq!(
        vault_call(
            &fixture,
            &server,
            &header,
            "PUT",
            &format!("/vault/items/{ITEM_ID}"),
            &json!({"request_id":"vault-stale","base_version":1,"data":first_item})
        )
        .status,
        409
    );
    let removed = item_data(
        &key,
        "removed-entry",
        "removed-revision",
        &json!({"password":"removed simulated secret"}),
    );
    assert_eq!(vault_call(&fixture,&server,&header,"POST","/vault/items",
        &json!({"request_id":"vault-create-removed","id":"removed-entry","base_version":0,"data":removed})).status,200);
    assert_eq!(
        vault_call(
            &fixture,
            &server,
            &header,
            "DELETE",
            "/vault/items/removed-entry",
            &json!({"request_id":"vault-delete","base_version":1})
        )
        .status,
        200
    );
    let before = vault_bytes(&fixture.connection());
    let artifact = fixture.directory.path().join("with-ciphertext");
    backup_ok(&fixture, "create", &fixture.db, Some(&artifact));
    backup_ok(&fixture, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "restored-ciphertext");
    assert_eq!(restored.count("PRAGMA user_version"), 19);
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
    for (name, sql) in [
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
    ] {
        let damaged = fixture.directory.path().join(name);
        fs::create_dir(&damaged).unwrap();
        copy_artifact_files(&original_backup, &damaged);
        let connection = Connection::open(damaged.join("database.sqlite3")).unwrap();
        connection.execute_batch(sql).unwrap();
        connection.close().unwrap();
        rehash_artifact(&damaged);
        let output = backup_command(&fixture, "check", &damaged, None)
            .output()
            .unwrap();
        assert!(!output.status.success(), "accepted damaged vault {name}");
        let target = fixture.directory.path().join(format!("rejected-{name}"));
        assert!(
            !backup_command(&fixture, "restore", &damaged, Some(&target))
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(!target.exists());
    }
    assert_no_pending(&fixture);
    println!(
        "PASS vault backup: actual AES-GCM data and both wraps retained; exact requests/history/tombstones; malformed envelope, foreign vault, missing receipt and false reference rejected without output publication"
    );
}

#[test]
fn schema_seventeen_backup_restores_to_vault_schema_without_rewriting_old_history() {
    let fixture = Fixture::new();
    let header = fixture.add("before-vault");
    let mut server = Server::start(&fixture);
    assert_eq!(
        push(
            &fixture,
            &server,
            &header,
            &put(
                "before-vault-write",
                "legacy-record",
                0,
                "retained before vault"
            )
        )
        .status,
        200
    );
    server.stop();
    let old = fixture.directory.path().join("schema17.sqlite3");
    schema_sixteen_copy(&fixture, &old);
    let connection = Connection::open(&old).unwrap();
    connection
        .execute_batch(include_str!("../../../migrations/0017_recurring_todos.sql"))
        .unwrap();
    connection.pragma_update(None, "user_version", 17).unwrap();
    let original_history = historical_state(&connection);
    connection.close().unwrap();
    let original_bytes = fs::read(&old).unwrap();
    let artifact = fixture.directory.path().join("schema17-backup");
    backup_ok(&fixture, "create", &old, Some(&artifact));
    backup_ok(&fixture, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "schema18-restored");
    assert_eq!(restored.count("PRAGMA user_version"), 19);
    assert_eq!(restored.count("SELECT count(*) FROM vault_objects"), 0);
    assert_eq!(restored.count("SELECT count(*) FROM vault_requests"), 0);
    assert_eq!(historical_state(&restored.connection()), original_history);
    assert_eq!(fs::read(old).unwrap(), original_bytes);
    let second = restored.directory.path().join("second-backup");
    backup_ok(&restored, "create", &restored.db, Some(&second));
    backup_ok(&restored, "check", &second, None);
    println!(
        "PASS schema17 backup: source unchanged, schema18 restore has empty vault and byte-identical historical receipts"
    );
}
