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
        c.execute("UPDATE mail_requests SET rule_version=3", [])
            .is_err()
    );
}
