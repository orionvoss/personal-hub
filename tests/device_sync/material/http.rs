use super::*;

const FILE_BYTES: &[u8] = b"Synthetic archived file\0\xff\x01\r\nretained after deletion";

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn data(title: &str, content: &str) -> Value {
    json!({"title":title,"collection":"Research","tags":["fixture"],"links":[],
        "content":content,"url":null,"file":null})
}

fn mutate(
    f: &Fixture,
    s: &Server,
    h: &Path,
    key: &str,
    id: &str,
    base: i64,
    op: Value,
) -> Response {
    call(
        f,
        s,
        h,
        "POST",
        "/materials/commands",
        Some(&json!({"request_id":key,"material_id":id,"base_version":base,"operation":op})),
    )
}

fn create(f: &Fixture, s: &Server, h: &Path, id: &str, kind: &str, data: Value) -> Response {
    mutate(
        f,
        s,
        h,
        &format!("create-{id}"),
        id,
        0,
        json!({"type":"create","kind":kind,"data":data}),
    )
}

fn upload(f: &Fixture, s: &Server, h: &Path, bytes: &[u8]) -> Value {
    let mut input = NamedTempFile::new_in(f.directory.path()).unwrap();
    input.write_all(bytes).unwrap();
    input.flush().unwrap();
    let result = NamedTempFile::new_in(f.directory.path()).unwrap();
    let output = Command::new("curl")
        .args([
            "--noproxy",
            "*",
            "--silent",
            "--show-error",
            "--max-time",
            "6",
            "--request",
            "POST",
            "--header",
            "Content-Type: application/octet-stream",
            "--header",
            "X-Personal-Hub-Sync-Protocol: 15",
            "--header",
        ])
        .arg(format!("X-Personal-Hub-Generation: {}", f.generation()))
        .arg("--header")
        .arg(format!("@{}", h.display()))
        .arg("--data-binary")
        .arg(format!("@{}", input.path().display()))
        .arg("--output")
        .arg(result.path())
        .args(["--write-out", "%{http_code}"])
        .arg(format!("http://{}/materials/blobs", s.address))
        .output()
        .unwrap();
    assert!(output.status.success(), "material upload transport failed");
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "200");
    serde_json::from_slice(&fs::read(result.path()).unwrap()).unwrap()
}

fn rows(f: &Fixture) -> Vec<Vec<String>> {
    [
        "SELECT json_array(id,kind,version,deleted,data) FROM material_entries ORDER BY id",
        "SELECT json_array(sequence,device_id,material_id,version,deleted,material_data) FROM sync_changes WHERE entity_type='material' ORDER BY sequence",
        "SELECT json_array(device_id,request_id,request_json,response_status,response_json,reference_sequence) FROM material_requests ORDER BY device_id,request_id",
        "SELECT json_array(hash,byte_length,hex(bytes)) FROM material_blobs ORDER BY hash",
    ].map(|sql| f.rows(sql)).to_vec()
}

#[test]
fn material_kinds_conflicts_and_real_file_backup_preserve_schema19_history() {
    let mut f = Fixture::new();
    let legacy_header = f.add("material-legacy");
    let mut old_server = Server::start(&f);
    assert_eq!(
        push(
            &f,
            &old_server,
            &legacy_header,
            &put(
                "pre-material",
                "old-record",
                0,
                "Original record and receipt"
            )
        )
        .status,
        200
    );
    old_server.stop();
    let old_history = f.rows("SELECT json_array(sequence,record_id,version,deleted,content,device_id) FROM sync_changes WHERE entity_type='record' ORDER BY sequence");
    let old_receipts = f.rows("SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM sync_requests ORDER BY device_id,request_id");
    let legacy = f.directory.path().join("schema19.sqlite3");
    schema_sixteen_copy(&f, &legacy);
    let c = Connection::open(&legacy).unwrap();
    for migration in [
        include_str!("../../../migrations/0017_recurring_todos.sql"),
        include_str!("../../../migrations/0018_vault.sql"),
        include_str!("../../../migrations/0019_mail.sql"),
    ] {
        c.execute_batch(migration).unwrap();
    }
    c.pragma_update(None, "user_version", 19).unwrap();
    c.close().unwrap();
    f.db = legacy;
    let mut s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 23);
    assert_eq!(f.rows("SELECT json_array(sequence,record_id,version,deleted,content,device_id) FROM sync_changes WHERE entity_type='record' ORDER BY sequence"), old_history);
    assert_eq!(f.rows("SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM sync_requests ORDER BY device_id,request_id"), old_receipts);
    let a = f.add("material-a");
    let b = f.add("material-b");

    let note = data(
        "Research note",
        "zircon observation and independent content",
    );
    let mut bookmark = data("Reference bookmark", "Source reference");
    bookmark["url"] = json!("https://example.invalid/reference");
    let mut file = data(
        "Actual binary file",
        "Original file retained with this history",
    );
    let hash = digest(FILE_BYTES);
    file["file"] = json!({"hash":hash,"bytes":FILE_BYTES.len(),
        "filename":"synthetic.bin","content_type":"application/octet-stream"});
    // Missing immutable content is not a stored receipt: the same request can
    // be accepted after its actual bytes have been uploaded.
    let missing = create(&f, &s, &a, "file", "file", file.clone());
    assert_eq!(missing.status, 400);
    assert_eq!(missing.body["error"], "material_blob_unavailable");
    assert_eq!(f.count("SELECT count(*) FROM material_requests"), 0);
    let sequence = f.count("SELECT coalesce(max(sequence),0) FROM sync_changes");
    assert_eq!(
        upload(&f, &s, &a, FILE_BYTES),
        json!({"hash":hash,"bytes":FILE_BYTES.len()})
    );
    assert_eq!(
        f.count("SELECT coalesce(max(sequence),0) FROM sync_changes"),
        sequence
    );

    for (id, kind, value) in [
        ("note", "note", note.clone()),
        ("bookmark", "bookmark", bookmark.clone()),
        ("file", "file", file.clone()),
    ] {
        let result = create(&f, &s, &a, id, kind, value);
        assert_eq!(result.status, 200, "{}", result.body);
        assert_eq!(result.body["material"]["version"], 1);
        let read = call(&f, &s, &b, "GET", &format!("/materials/entries/{id}"), None);
        assert_eq!(read.status, 200);
        assert_eq!(read.body["material"], result.body["material"]);
    }
    let found = call(
        &f,
        &s,
        &a,
        "GET",
        "/materials/entries?kind=note&collection=Research&tag=fixture&q=zircon",
        None,
    );
    assert_eq!(found.status, 200);
    assert_eq!(found.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(found.body["items"][0]["id"], "note");
    let first_page = call(&f, &s, &a, "GET", "/materials/entries?limit=2", None);
    assert_eq!(first_page.status, 200);
    assert_eq!(first_page.body["items"].as_array().unwrap().len(), 2);
    assert_eq!(first_page.body["has_more"], true);
    let second_page = call(
        &f,
        &s,
        &a,
        "GET",
        &format!(
            "/materials/entries?limit=2&after={}",
            first_page.body["next_after"].as_str().unwrap()
        ),
        None,
    );
    assert_eq!(second_page.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(second_page.body["has_more"], false);
    let downloaded = call(&f, &s, &b, "GET", &format!("/materials/blobs/{hash}"), None);
    assert_eq!(downloaded.status, 200);
    assert_eq!(downloaded.bytes, FILE_BYTES);

    let mut remote = note.clone();
    remote["content"] = json!("First terminal retained text");
    let updated = mutate(
        &f,
        &s,
        &a,
        "note-update",
        "note",
        1,
        json!({"type":"replace","data":remote}),
    );
    assert_eq!(updated.status, 200);
    let mut local = note;
    local["content"] = json!("Second terminal independent text");
    let conflict_op = json!({"type":"replace","data":local});
    let conflict = mutate(&f, &s, &b, "note-stale", "note", 1, conflict_op.clone());
    assert_eq!(conflict.status, 409);
    assert_eq!(conflict.body["error"], "version_conflict");
    assert_eq!(conflict.body["current"], updated.body["material"]);
    assert_eq!(
        mutate(&f, &s, &b, "note-stale", "note", 1, conflict_op.clone()).body,
        conflict.body
    );
    let conflicts = call(&f, &s, &b, "GET", "/sync/conflicts", None);
    assert_eq!(conflicts.status, 200);
    assert_eq!(
        f.count(
            "SELECT count(*) FROM sync_conflicts WHERE entity_type='material' AND entity_id='note'"
        ),
        1
    );
    let selected = mutate(
        &f,
        &s,
        &b,
        "note-explicit-new-version",
        "note",
        2,
        conflict_op,
    );
    assert_eq!(selected.status, 200);
    assert_eq!(selected.body["material"]["version"], 3);
    bookmark["url"] = json!("https://example.invalid/revised");
    file["file"]["filename"] = json!("archived-fixture.bin");
    for (id, value) in [("bookmark", bookmark), ("file", file.clone())] {
        let result = mutate(
            &f,
            &s,
            &a,
            &format!("replace-{id}"),
            id,
            1,
            json!({"type":"replace","data":value}),
        );
        assert_eq!(result.status, 200, "{}", result.body);
        assert_eq!(result.body["material"]["version"], 2);
    }
    for (id, version) in [("note", 3), ("bookmark", 2), ("file", 2)] {
        let deleted = mutate(
            &f,
            &s,
            &a,
            &format!("delete-{id}"),
            id,
            version,
            json!({"type":"delete"}),
        );
        assert_eq!(deleted.status, 200, "{}", deleted.body);
        assert_eq!(deleted.body["material"]["deleted"], true);
        assert_eq!(deleted.body["material"]["data"], Value::Null);
        let read = call(&f, &s, &b, "GET", &format!("/materials/entries/{id}"), None);
        assert_eq!(read.body["material"], deleted.body["material"]);
    }
    let resurrection = mutate(
        &f,
        &s,
        &b,
        "file-resurrection",
        "file",
        0,
        json!({"type":"create","kind":"file","data":file}),
    );
    assert_eq!(resurrection.status, 409);
    assert_eq!(resurrection.body["error"], "material_deleted");
    assert!(
        call(&f, &s, &a, "GET", "/materials/entries", None).body["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        call(&f, &s, &b, "GET", &format!("/materials/blobs/{hash}"), None).bytes,
        FILE_BYTES
    );

    // The byte budget must paginate complete snapshots even when count permits all three.
    let escaped_content = "\u{0001}".repeat(64 * 1024);
    for id in ["byte-page-a", "byte-page-b", "byte-page-c"] {
        let mut entry = data(id, &escaped_content);
        entry["collection"] = json!("ResponseBudget");
        let created = create(&f, &s, &a, id, "note", entry);
        assert_eq!(created.status, 200, "{}", created.body);
    }
    let first = call(
        &f,
        &s,
        &a,
        "GET",
        "/materials/entries?collection=ResponseBudget&limit=100",
        None,
    );
    assert_eq!(first.status, 200);
    assert_eq!(first.body["items"].as_array().unwrap().len(), 2);
    assert_eq!(first.body["has_more"], true);
    assert_eq!(first.body["next_after"], "byte-page-b");
    let second = call(
        &f,
        &s,
        &a,
        "GET",
        &format!(
            "/materials/entries?collection=ResponseBudget&limit=100&after={}",
            first.body["next_after"].as_str().unwrap()
        ),
        None,
    );
    assert_eq!(second.status, 200);
    assert_eq!(second.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(second.body["has_more"], false);
    assert_eq!(second.body["next_after"], Value::Null);
    let mut page_ids = Vec::new();
    for page in [&first, &second] {
        assert!(page.bytes.len() <= 1024 * 1024);
        for item in page.body["items"].as_array().unwrap() {
            assert_eq!(item["data"]["content"].as_str().unwrap(), escaped_content);
            page_ids.push(item["id"].as_str().unwrap());
        }
    }
    assert_eq!(page_ids, ["byte-page-a", "byte-page-b", "byte-page-c"]);
    s.stop();

    let before = rows(&f);
    let artifact = f.directory.path().join("materials-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "materials-restored");
    assert_eq!(rows(&restored), before);
    let bytes: Vec<u8> = restored
        .connection()
        .query_row(
            "SELECT bytes FROM material_blobs WHERE hash=?1",
            [&hash],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(bytes, FILE_BYTES);
    assert_eq!(restored.rows("SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM sync_requests ORDER BY device_id,request_id"), old_receipts);

    // Both the replacement blob's digest and the outer manifest are correct.
    // It is the retained history of the deleted file that proves inconsistency.
    let damaged = f.directory.path().join("materials-history-damaged");
    fs::create_dir(&damaged).unwrap();
    copy_artifact_files(&artifact, &damaged);
    let altered = vec![0_u8; FILE_BYTES.len()];
    let c = Connection::open(damaged.join("database.sqlite3")).unwrap();
    c.execute(
        "UPDATE material_blobs SET hash=?1,bytes=?2 WHERE hash=?3",
        rusqlite::params![digest(&altered), altered, hash],
    )
    .unwrap();
    c.close().unwrap();
    rehash_artifact(&damaged);
    assert!(
        !backup_command(&f, "check", &damaged, None)
            .output()
            .unwrap()
            .status
            .success()
    );
}
