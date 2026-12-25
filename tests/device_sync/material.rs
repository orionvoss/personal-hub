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
        ])
        .arg("--header")
        .arg(format!("X-Personal-Hub-Sync-Protocol: {SYNC_PROTOCOL}"))
        .arg("--header")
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
        "SELECT json_array(sequence,receipt_namespace,material_id,version,deleted,material_data) FROM object_changes WHERE entity_type='material' ORDER BY sequence",
        "SELECT json_array(receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence) FROM material_requests ORDER BY receipt_namespace,request_id",
        "SELECT json_array(hash,byte_length,hex(bytes)) FROM material_blobs ORDER BY hash",
    ].map(|sql| f.rows(sql)).to_vec()
}

#[test]
fn material_kinds_conflicts_and_real_file_backup() {
    let f = Fixture::new();
    let a = f.add("material-a");
    let b = f.add("material-b");
    let mut s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), SCHEMA_VERSION);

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
    let sequence = f.count("SELECT coalesce(max(sequence),0) FROM object_changes");
    assert_eq!(
        upload(&f, &s, &a, FILE_BYTES),
        json!({"hash":hash,"bytes":FILE_BYTES.len()})
    );
    assert_eq!(
        f.count("SELECT coalesce(max(sequence),0) FROM object_changes"),
        sequence
    );

    // Simulate a database failure while processing private note content.
    f.connection()
        .execute_batch(
            "CREATE TRIGGER fail_note BEFORE INSERT ON material_entries
        BEGIN SELECT RAISE(ABORT, 'private-material-db-detail'); END;",
        )
        .unwrap();
    assert_eq!(create(&f, &s, &a, "note", "note", note.clone()).status, 500);
    f.connection()
        .execute_batch("DROP TRIGGER fail_note")
        .unwrap();
    let log = fs::read_to_string(&s.log).unwrap();
    assert!(log.contains("/materials/commands") && log.contains("status=500"));
    assert!(!log.contains("private-material-db-detail") && !log.contains("zircon observation"));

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

    // Both the replacement blob's digest and the outer manifest are correct.
    // It is the retained history of the deleted file that proves inconsistency.
    let altered = vec![0_u8; FILE_BYTES.len()];
    let sql = format!(
        "UPDATE material_blobs SET hash='{}',bytes=X'{}' WHERE hash='{}';",
        digest(&altered),
        "00".repeat(FILE_BYTES.len()),
        hash
    );
    assert_corruptions_rejected(&f, &artifact, &[("history-damaged", &sql)]);
}

fn storage_report(f: &Fixture) -> Value {
    let output = f.admin(&["storage"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn unused_upload_grace_deduplication_and_shared_history() {
    let f = Fixture::new();
    let h = f.add("file-owner");
    let mut s = Server::start(&f);
    let age = || {
        f.connection()
            .execute("UPDATE material_blobs SET uploaded_at=1", [])
            .unwrap()
    };
    let collect = || assert!(f.admin(&["collect-uploads"]).status.success());
    upload(&f, &s, &h, b"cancel");
    upload(&f, &s, &h, FILE_BYTES);
    age();
    upload(&f, &s, &h, FILE_BYTES);
    let stats = storage_report(&f);
    assert_eq!(stats["material_bytes"], FILE_BYTES.len() + 6);
    assert_eq!(
        stats["unused_uploads"],
        json!({"count":2,"bytes":FILE_BYTES.len()+6,"eligible_count":1,"eligible_bytes":6})
    );
    collect();
    assert_eq!(storage_report(&f)["material_bytes"], FILE_BYTES.len());
    let mut file = data("Shared file", "fixture");
    file["file"] = json!({"hash":digest(FILE_BYTES),"bytes":FILE_BYTES.len(),"filename":"shared.bin","content_type":"application/octet-stream"});
    for id in ["a", "b"] {
        assert_eq!(create(&f, &s, &h, id, "file", file.clone()).status, 200);
    }
    age();
    collect();
    assert_eq!(storage_report(&f)["unused_uploads"]["count"], 0);
    for id in ["a", "b"] {
        assert_eq!(
            mutate(
                &f,
                &s,
                &h,
                &format!("del-{id}"),
                id,
                1,
                json!({"type":"delete"})
            )
            .status,
            200
        );
    }
    collect();
    let stats = storage_report(&f);
    assert_eq!(stats["material_bytes"], FILE_BYTES.len());
    assert_eq!(
        stats["modules"]["material"],
        json!({"active":0,"deleted":2,"changes":4,"receipts":4})
    );
    let dest = f.directory.path().join("collected");
    let backup = f.admin(&[
        "backup",
        "create",
        f.db.to_str().unwrap(),
        dest.to_str().unwrap(),
    ]);
    assert!(
        backup.status.success(),
        "{}",
        String::from_utf8_lossy(&backup.stderr)
    );
    s.stop();
}

#[test]
fn replaced_and_deleted_files_release_disk_and_checkpoint_restores() {
    let f = Fixture::new();
    let h = f.add("file-owner");
    let mut s = Server::start(&f);
    let mut file = data("Large file", "fixture");
    for version in 0..2 {
        let bytes = vec![version as u8; 2 * 1024 * 1024];
        upload(&f, &s, &h, &bytes);
        file["file"] = json!({"hash":digest(&bytes),"bytes":bytes.len(),"filename":"file.bin","content_type":"application/octet-stream"});
        let response = if version == 0 {
            create(&f, &s, &h, "big", "file", file.clone())
        } else {
            mutate(
                &f,
                &s,
                &h,
                "swap",
                "big",
                1,
                json!({"type":"replace","data":file}),
            )
        };
        assert_eq!(response.status, 200, "{}", response.body);
    }
    let run = |args: &[&str]| {
        let out = f.admin(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    let collect = || {
        let db = f.connection();
        db.execute_batch(
            "UPDATE material_blobs SET uploaded_at=1; PRAGMA wal_checkpoint(TRUNCATE)",
        )
        .unwrap();
        drop(db);
        let before = f.db.metadata().unwrap().len();
        run(&["collect-uploads"]);
        assert!(before > f.db.metadata().unwrap().len() + 1024 * 1024);
    };
    collect();
    assert_eq!(f.count("SELECT count(*) FROM material_blobs"), 1);
    run(&["prune-history", "0"]);
    assert_eq!(f.count("SELECT count(*) FROM material_requests"), 0);
    assert_eq!(f.count("SELECT count(*) FROM object_changes"), 1);
    assert_eq!(
        mutate(
            &f,
            &s,
            &h,
            "swap",
            "big",
            1,
            json!({"type":"replace","data":file})
        )
        .body["error"],
        "receipt_expired"
    );
    assert_eq!(
        mutate(&f, &s, &h, "delete-big", "big", 2, json!({"type":"delete"})).status,
        200
    );
    collect();
    assert_eq!(f.count("SELECT count(*) FROM material_blobs"), 0);
    let dest = f.directory.path().join("checkpoint");
    let restored = f.directory.path().join("restored");
    run(&[
        "backup",
        "create",
        f.db.to_str().unwrap(),
        dest.to_str().unwrap(),
    ]);
    run(&[
        "backup",
        "restore",
        dest.to_str().unwrap(),
        restored.to_str().unwrap(),
    ]);
    run(&["prune-history", "0"]);
    s.stop();
}
