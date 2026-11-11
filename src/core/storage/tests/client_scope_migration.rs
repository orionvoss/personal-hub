use super::*;

fn retained(c: &Connection) -> Vec<Vec<String>> {
    [
        "SELECT json_array(id,hex(token_hash),revoked,acknowledged_cursor,baseline_required,baseline_seen_cursor) FROM devices ORDER BY id",
        "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM sync_requests ORDER BY device_id,request_id",
        "SELECT json_array(sequence,record_id,version,deleted,content,device_id) FROM sync_changes ORDER BY sequence",
        "SELECT json_array(hex(token_hash),client_id,epoch,program,csrf,created_at,last_seen,expires_at,revoked) FROM owner_sessions ORDER BY token_hash",
        "SELECT json_array(generation,restored_from_generation,restored_from_backup,restored_at_utc,baseline_sequence) FROM sync_history",
    ]
    .into_iter()
    .map(|sql| {
        c.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    })
    .collect()
}

#[test]
fn client_scope_migration_preserves_old_progress_receipts_and_sessions_atomically() {
    let mut c = Connection::open_in_memory().unwrap();
    migrate(&mut c, &MIGRATIONS[..21]).unwrap();
    c.execute_batch(
        "INSERT INTO devices(id,token_hash,acknowledged_cursor) VALUES('legacy',zeroblob(32),1);
         INSERT INTO devices(id,token_hash,revoked,baseline_required) VALUES('revoked',randomblob(32),1,1);
         INSERT INTO sync_records VALUES('one',1,0,'fixture');
         INSERT INTO sync_changes(record_id,version,deleted,content,device_id) VALUES('one',1,0,'fixture','legacy');
         UPDATE owner_access SET verifier=zeroblob(32),epoch=1;
         INSERT INTO owner_sessions(token_hash,client_id,epoch,program,csrf,created_at,last_seen,expires_at)
         VALUES(zeroblob(32),'legacy',1,1,lower(hex(zeroblob(32))),10,11,100);",
    )
    .unwrap();
    c.execute(
        "INSERT INTO sync_requests VALUES('legacy','old-request',?1,200,?2)",
        (
            r#"{ "request_id":"old-request","record_id":"one","base_version":0,"operation":{"type":"put","content":"fixture"} }"#,
            r#"{ "record":{"id":"one","version":1,"deleted":false,"content":"fixture"},"sequence":1 }"#,
        ),
    )
    .unwrap();
    let before = retained(&c);
    let schema = schema_objects(&c).unwrap();
    let mut failing = MIGRATIONS;
    failing[21].sql = Box::leak(
        format!(
            "{}\nCREATE TABLE devices(collision TEXT);",
            MIGRATIONS[21].sql
        )
        .into_boxed_str(),
    );
    assert!(migrate(&mut c, &failing).is_err());
    assert_eq!(version(&c), 21);
    assert_eq!(schema_objects(&c).unwrap(), schema);
    assert_eq!(retained(&c), before);

    migrate(&mut c, &MIGRATIONS).unwrap();
    assert_eq!(version(&c), SCHEMA_VERSION);
    assert_eq!(retained(&c), before);
    assert_eq!(
        c.query_row(
            "SELECT count(*) FROM devices WHERE sync_scope='all' AND baseline_target=0",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap(),
        2,
    );
    assert!(
        c.execute("UPDATE devices SET sync_scope='unknown'", [])
            .is_err()
    );
    assert!(
        c.execute("UPDATE devices SET baseline_target=-1", [])
            .is_err()
    );
}
