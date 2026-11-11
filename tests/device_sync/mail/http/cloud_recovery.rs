use super::*;

#[test]
fn mail_cloud_read_then_delete_uses_observed_revision() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let h = browser(&f, &s, &key);
    create_account(&f, &s, &h, "cloud", "cloud_mail", peer.origin());
    cloud_connect(&f, &s, &h, "cloud", "11");
    let synced = operation(&f, &s, &h, "initial", "cloud", json!({"type":"sync"}));
    assert_eq!(synced["data"]["state"], "confirmed");
    let id = source_object(&f, "cloud", "1");
    let current = object(&f, &s, &h, "messages", &id);
    let read = operation(
        &f,
        &s,
        &h,
        "read",
        "cloud",
        json!({"type":"set_read","message_id":id,"source_version":current["version"],"is_read":true}),
    );
    assert_eq!(read["data"]["state"], "confirmed", "{read}");
    let read_message = object(&f, &s, &h, "messages", &id);
    assert_eq!(read_message["data"]["is_read"], true);
    assert_ne!(
        read_message["data"]["remote_revision"],
        current["data"]["remote_revision"]
    );
    let deleted = operation(
        &f,
        &s,
        &h,
        "delete",
        "cloud",
        json!({"type":"delete","message_id":id,"source_version":read_message["version"]}),
    );
    assert_eq!(
        deleted["data"]["state"], "confirmed",
        "acknowledged read left a stale source revision: {deleted}"
    );
    assert_eq!(
        object(&f, &s, &h, "messages", &id)["data"]["remote_missing"],
        true
    );
    peer.assert_clean();
    s.stop();
}
