use super::*;

#[test]
fn mail_search_streaming_validation_keeps_exact_content_and_row_coverage() {
    let mut c = Connection::open_in_memory().unwrap();
    // Permissive fixture columns let the validator encounter invalid SQLite types.
    // Full backup validation additionally checks the production STRICT schema.
    c.execute_batch(
        "CREATE TABLE mail_blobs(hash TEXT PRIMARY KEY,bytes);
        CREATE TABLE mail_message_search(object_id TEXT PRIMARY KEY,text);",
    )
    .unwrap();
    let body = json!({"text": "UPPER Case 中文\\\"\n".repeat(4096), "html":"<p>preserved original HTML</p>"});
    let raw = serde_json::to_vec(&body).unwrap();
    let hash = mail::storage::hash_bytes(&raw);
    c.execute("INSERT INTO mail_blobs VALUES(?1,?2)", (&hash, &raw))
        .unwrap();
    let mut objects = BTreeMap::new();
    let mut eager = BTreeMap::new();
    // Reverse/mixed-case insertion verifies the same binary ID order as BTreeMap.
    for id in ["message-z", "message-a", "message-A"] {
        let body_ref = if id == "message-z" {
            Value::Null
        } else {
            json!({"hash":hash,"bytes":raw.len()})
        };
        let message: MessageData = serde_json::from_value(json!({
            "account_id":"account","remote_id":id,"folder_ids":[],"remote_revision":null,
            "subject":id,"from":{"name":"From Name","address":"Sender@example.test"},
            "to":[{"name":"Receiver","address":"recipient@example.test"}],"cc":[],"reply_to":[],
            "received_at":null,"sent_at":null,"is_read":false,"is_draft":false,"remote_missing":false,
            "body":body_ref,"raw":null,"mime":null,"attachments":[],"content_complete":false,
            "content_error":null,"local":{"read":false,"tags":["Tag"],"archived":false,"links":[]}
        })).unwrap();
        let text = mail::storage::search_text(
            &message,
            if message.body.is_some() {
                &body
            } else {
                &Value::Null
            },
        );
        c.execute("INSERT INTO mail_message_search VALUES(?1,?2)", (id, &text))
            .unwrap();
        eager.insert(id.to_owned(), text);
        objects.insert(
            id.to_owned(),
            Snapshot {
                id: id.into(),
                kind: mail::Kind::Message,
                version: 1,
                deleted: false,
                data: Some(Data::Message(Box::new(message))),
            },
        );
    }
    let actual: BTreeMap<String, String> = c
        .prepare("SELECT object_id,text FROM mail_message_search")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(eager, actual);
    validate_search(&c, &objects).unwrap();
    for (sql, error) in [
        (
            "DELETE FROM mail_message_search WHERE object_id='message-a'",
            SEARCH_MISMATCH,
        ),
        (
            "INSERT INTO mail_message_search VALUES('zz-extra','unexpected')",
            SEARCH_MISMATCH,
        ),
        (
            "UPDATE mail_message_search SET text='different' WHERE object_id='message-a'",
            SEARCH_MISMATCH,
        ),
        (
            "UPDATE mail_message_search SET text=zeroblob(1) WHERE object_id='message-a'",
            "invalid mail search text",
        ),
        (
            "UPDATE mail_blobs SET bytes=CAST(bytes AS TEXT)",
            "cannot read mail body",
        ),
        (
            "UPDATE mail_blobs SET bytes=x'7b'",
            "invalid stored mail body",
        ),
    ] {
        let tx = c.transaction().unwrap();
        tx.execute(sql, []).unwrap();
        assert!(
            validate_search(&tx, &objects).unwrap_err().contains(error),
            "{sql}"
        );
        tx.rollback().unwrap();
    }
    validate_search(&c, &objects).unwrap();
}
