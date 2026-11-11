use crate::modules::mail::providers::*;
use serde_json::json;

pub(super) fn array(raw: &Value) -> Result<&Vec<Value>> {
    raw["value"]
        .as_array()
        .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))
}
fn address(value: &Value) -> Option<Address> {
    let a = &value["emailAddress"];
    Some(Address {
        name: text(a, "name"),
        address: a["address"].as_str()?.to_owned(),
    })
}
fn addresses(value: &Value) -> Vec<Address> {
    value
        .as_array()
        .map(|v| v.iter().filter_map(address).collect())
        .unwrap_or_default()
}
pub(super) fn parse_message(raw: Value, folder: Option<&str>) -> Result<RemoteMessage> {
    let id = remote_id(&raw, "id")?;
    let folder_id = raw["parentFolderId"]
        .as_str()
        .or(folder)
        .unwrap_or("")
        .to_owned();
    let content = text(&raw["body"], "content");
    let html = raw["body"]["contentType"]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case("html"));
    Ok(RemoteMessage {
        id,
        folder_id,
        folder_ids: Vec::new(),
        thread_id: raw["conversationId"].as_str().map(str::to_owned),
        subject: text(&raw, "subject"),
        from: address(&raw["from"]),
        to: addresses(&raw["toRecipients"]),
        cc: addresses(&raw["ccRecipients"]),
        bcc: addresses(&raw["bccRecipients"]),
        reply_to: addresses(&raw["replyTo"]),
        received_at: raw["receivedDateTime"].as_str().map(str::to_owned),
        sent_at: raw["sentDateTime"].as_str().map(str::to_owned),
        is_read: raw["isRead"].as_bool().unwrap_or(false),
        is_draft: raw["isDraft"].as_bool().unwrap_or(false),
        remote_revision: raw["changeKey"].as_str().map(str::to_owned),
        body_text: if html { String::new() } else { content.clone() },
        body_html: if html { content } else { String::new() },
        raw,
        mime: None,
        attachments: Vec::new(),
    })
}
pub(super) fn parse_attachment(mut raw: Value) -> Result<RemoteAttachment> {
    let remote_id = remote_id(&raw, "id")?;
    let reference_url = raw["sourceUrl"].as_str().map(str::to_owned);
    // contentBytes is duplicated binary transport, not metadata; actual bytes are fetched using $value.
    if let Some(object) = raw.as_object_mut() {
        object.remove("contentBytes");
    }
    Ok(RemoteAttachment {
        remote_id,
        name: text(&raw, "name"),
        content_type: text(&raw, "contentType"),
        byte_length: raw["size"].as_u64().unwrap_or(0),
        bytes: None,
        complete: false,
        reference_url,
        raw,
    })
}
pub(super) fn draft_body(draft: &Draft) -> Value {
    let recipients = |addresses: &[Address]| -> Vec<Value> {
        addresses
            .iter()
            .map(|a| json!({"emailAddress":{"address":a.address,"name":a.name}}))
            .collect()
    };
    json!({"subject":draft.subject,"body":{"contentType":if draft.body_html.is_empty(){"Text"}else{"HTML"},"content":if draft.body_html.is_empty(){&draft.body_text}else{&draft.body_html}},"toRecipients":recipients(&draft.to),"ccRecipients":recipients(&draft.cc),"bccRecipients":recipients(&draft.bcc)})
}
