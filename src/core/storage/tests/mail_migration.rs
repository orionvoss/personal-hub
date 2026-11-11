use super::*;

#[test]
fn mail_rule_migration_preserves_receipt_bytes_and_tags_existing_rows_as_one() {
    let mut c = Connection::open_in_memory().unwrap();
    migrate(&mut c, &MIGRATIONS[..20]).unwrap();
    c.execute_batch("INSERT INTO devices(id,token_hash) VALUES('legacy',zeroblob(32));
        INSERT INTO mail_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence)
        VALUES('legacy','old-request','{\"legacy\": true}',409,'{\"error\":\"mail_recipient_required\"}',0);").unwrap();
    let receipt = |c: &Connection| {
        c.query_row(
        "SELECT request_json,response_status,response_json,reference_sequence FROM mail_requests", [],
        |r| Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?))
    ).unwrap()
    };
    let before = receipt(&c);
    let schema = schema_objects(&c).unwrap();
    let mut failing = MIGRATIONS;
    failing[20].sql = Box::leak(
        format!(
            "{}\nCREATE TABLE mail_requests(conflict TEXT);",
            MIGRATIONS[20].sql
        )
        .into_boxed_str(),
    );
    assert!(migrate(&mut c, &failing).is_err());
    assert_eq!(version(&c), 20);
    assert_eq!(schema_objects(&c).unwrap(), schema);
    assert_eq!(receipt(&c), before);
    migrate(&mut c, &MIGRATIONS).unwrap();
    assert_eq!(version(&c), SCHEMA_VERSION);
    assert_eq!(receipt(&c), before);
    assert_eq!(
        c.query_row("SELECT rule_version FROM mail_requests", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert!(
        c.execute("UPDATE mail_requests SET rule_version=4", [])
            .is_err()
    );
}

#[test]
fn mail_provider_migration_preserves_oauth_and_rule_receipts_with_atomic_rollback() {
    let mut connection = Connection::open_in_memory().unwrap();
    connection
        .pragma_update(None, "foreign_keys", true)
        .unwrap();
    migrate(&mut connection, &MIGRATIONS[..22]).unwrap();
    connection.execute_batch(r#"
        INSERT INTO devices(id,token_hash) VALUES('mail-install',zeroblob(32));
        INSERT INTO mail_objects(id,kind,version,deleted,data)
        VALUES('existing-account','account',7,0,'{ "provider": "graph", "kept": true }');
        INSERT INTO mail_credentials(account_id,revision,encrypted_json)
        VALUES('existing-account',4,'{ "format": 1, "synthetic_ciphertext": "unchanged" }');
        INSERT INTO mail_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence,rule_version)
        VALUES('mail-install','rule-one','{ "request": 1 }',409,'{ "error": "mail_recipient_required" }',0,1),
              ('mail-install','rule-two','{ "request": 2 }',200,'{ "mail": null, "sequence": 0 }',0,2);
        INSERT INTO mail_authorizations(state_hash,account_id,account_version,provider,owner_session_hash,client_id,generation,private_json,expires_at,consumed)
        VALUES(printf('%064d',1),'existing-account',7,'graph',zeroblob(32),'mail-install',printf('%064d',9),'{ "format": 1, "encrypted": "unconsumed-pkce" }',2000000000,0),
              (printf('%064d',2),'existing-account',6,'cloud_mail',zeroblob(32),'mail-install',printf('%064d',9),'{ "format": 1, "encrypted": "consumed-selection" }',1999999999,1);
        INSERT INTO mail_blobs(hash,byte_length,bytes) VALUES(printf('%064d',3),5,x'000102ff00');
    "#).unwrap();
    let snapshot = |connection: &Connection| {
        [
            "SELECT json_array(device_id,request_id,request_json,response_status,response_json,reference_sequence,rule_version) FROM mail_requests ORDER BY request_id",
            "SELECT json_array(state_hash,account_id,account_version,provider,hex(owner_session_hash),client_id,generation,private_json,expires_at,consumed) FROM mail_authorizations ORDER BY state_hash",
            "SELECT json_array(id,kind,version,deleted,data) FROM mail_objects ORDER BY id",
            "SELECT json_array(account_id,revision,encrypted_json) FROM mail_credentials ORDER BY account_id",
            "SELECT json_array(hash,byte_length,hex(bytes)) FROM mail_blobs ORDER BY hash",
        ].map(|sql| connection.prepare(sql).unwrap().query_map([],|row|row.get::<_,String>(0)).unwrap().collect::<Result<Vec<_>,_>>().unwrap())
    };
    let before = snapshot(&connection);
    let schema = schema_objects(&connection).unwrap();
    let mut failing = MIGRATIONS;
    failing[22].sql = Box::leak(
        format!(
            "{}\nCREATE TABLE mail_authorizations(conflict TEXT);",
            MIGRATIONS[22].sql
        )
        .into_boxed_str(),
    );
    assert!(migrate(&mut connection, &failing).is_err());
    assert_eq!(version(&connection), 22);
    assert_eq!(schema_objects(&connection).unwrap(), schema);
    assert_eq!(snapshot(&connection), before);
    assert!(
        connection
            .execute(
                "UPDATE mail_authorizations SET provider='gmail' WHERE consumed=0",
                []
            )
            .is_err()
    );
    assert!(
        connection
            .execute(
                "UPDATE mail_requests SET rule_version=3 WHERE request_id='rule-two'",
                []
            )
            .is_err()
    );

    migrate(&mut connection, &MIGRATIONS).unwrap();
    assert_eq!(version(&connection), 23);
    assert_eq!(snapshot(&connection), before);
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap(),
        0
    );
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM mail_hosted_provisions", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        connection
            .execute(
                "UPDATE mail_authorizations SET provider='gmail' WHERE consumed=0",
                []
            )
            .unwrap(),
        1
    );
    assert_eq!(
        connection
            .execute(
                "UPDATE mail_requests SET rule_version=3 WHERE request_id='rule-two'",
                []
            )
            .unwrap(),
        1
    );
    assert!(
        connection
            .execute("UPDATE mail_requests SET rule_version=4", [])
            .is_err()
    );
    assert!(
        connection
            .execute(
                "UPDATE mail_authorizations SET provider='untrusted-provider'",
                []
            )
            .is_err()
    );
}
