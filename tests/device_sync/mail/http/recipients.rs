use super::*;

pub(super) fn bcc_only(account: &str) -> Value {
    let mut data = draft_data(account, "Explicit Bcc-only send");
    let recipient = data["to"].take();
    data["bcc"] = recipient;
    data["to"] = json!([]);
    data
}

pub(super) fn legacy_rejection_remains_cached(f: &Fixture, s: &Server, h: &Path) {
    // A synthetic schema-20 rejection, preserved byte-for-byte by schema 21.
    let canonical = r#"{"request_id":"legacy-recipient","mail_object_id":"legacy-recipient-op","base_version":0,"operation":{"type":"queue","account_id":"outlook","action":{"type":"send","draft_id":"graph-draft","draft_version":1,"retry_of":null,"duplicate_warning_ack":false}}}"#;
    let response = json!({"error":"mail_recipient_required","current":null});
    let c = f.connection();
    let device: String = c
        .query_row(
            "SELECT device_id FROM mail_requests WHERE request_id='create-graph-draft'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let reference: i64 = c
        .query_row("SELECT max(sequence) FROM sync_changes", [], |r| r.get(0))
        .unwrap();
    c.execute("INSERT INTO mail_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence,rule_version) VALUES(?1,'legacy-recipient',?2,409,?3,?4,1)",
        (device, canonical, response.to_string(), reference)).unwrap();
    let request: Value = serde_json::from_str(canonical).unwrap();
    let retried = call(
        f,
        s,
        h,
        "POST",
        "/mail/operations",
        Some(&json!({
            "request_id":request["request_id"],"id":request["mail_object_id"],"base_version":0,
            "account_id":"outlook","action":request["operation"]["action"],"confirm":true
        })),
    );
    assert_eq!(retried.status, 409, "{}", retried.body);
    assert_eq!(retried.body, response);
    assert_eq!(
        c.query_row(
            "SELECT request_json FROM mail_requests WHERE request_id='legacy-recipient'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        canonical
    );
    assert_eq!(
        f.count("SELECT rule_version FROM mail_requests WHERE request_id='legacy-recipient'"),
        1
    );
    assert_eq!(
        f.count("SELECT rule_version FROM mail_requests WHERE request_id='create-graph-draft'"),
        2
    );
}

pub(super) fn assert_graph_recipients(f: &Fixture, remote: &str) {
    let id = source_object(f, "outlook", remote);
    let hash: String = f
        .connection()
        .query_row(
            "SELECT json_extract(data,'$.raw.hash') FROM mail_objects WHERE id=?1",
            [&id],
            |r| r.get(0),
        )
        .unwrap();
    let raw: Value = serde_json::from_slice(&bytes(f, &hash)).unwrap();
    assert_eq!(raw["message"]["toRecipients"], json!([]));
    assert_eq!(
        raw["message"]["bccRecipients"][0]["emailAddress"]["address"],
        "recipient@example.test"
    );
}

pub(super) fn cloud_still_rejects_bcc(f: &Fixture, s: &Server, h: &Path) {
    let response = call(
        f,
        s,
        h,
        "POST",
        "/mail/drafts",
        Some(&json!({
            "request_id":"cloud-bcc","id":"unsupported-bcc","base_version":0,"data":bcc_only("cloud-one")
        })),
    );
    assert_eq!(response.status, 409);
    assert_eq!(response.body["error"], "mail_capability_unavailable");
    assert_eq!(
        f.count("SELECT rule_version FROM mail_requests WHERE request_id='cloud-bcc'"),
        2
    );
}
