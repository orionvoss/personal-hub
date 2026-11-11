use crate::modules::mail::providers::*;
use sha2::{Digest, Sha256};

pub(super) fn number(value: &Value, key: &str) -> Result<i64> {
    value[key]
        .as_i64()
        .filter(|v| *v > 0 && *v <= 9_007_199_254_740_991)
        .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))
}
pub(super) fn id_number(id: &str) -> Result<i64> {
    let value = id
        .parse::<i64>()
        .ok()
        .filter(|v| *v > 0 && *v <= 9_007_199_254_740_991 && v.to_string() == id)
        .ok_or_else(|| ProviderError::new("mail_invalid_remote_id"))?;
    Ok(value)
}
fn addresses(value: &Value) -> Vec<Address> {
    let decoded = if let Some(s) = value.as_str() {
        serde_json::from_str(s).ok()
    } else {
        Some(value.clone())
    };
    decoded
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|v| {
            let address = v.as_str().or_else(|| v["address"].as_str())?;
            Some(Address {
                name: text(v, "name"),
                address: address.to_owned(),
            })
        })
        .collect()
}
pub(super) fn parse_message(raw: Value) -> Result<RemoteMessage> {
    let id = number(&raw, "emailId")?.to_string();
    let kind = raw["type"]
        .as_i64()
        .filter(|v| matches!(v, 0 | 1))
        .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
    let mut to = addresses(&raw["recipient"]);
    if to.is_empty() && !text(&raw, "toEmail").is_empty() {
        to.push(Address {
            name: text(&raw, "toName"),
            address: text(&raw, "toEmail"),
        });
    }
    let from = raw["sendEmail"].as_str().map(|s| Address {
        name: text(&raw, "name"),
        address: s.to_owned(),
    });
    // The pinned source persists SQLite CURRENT_TIMESTAMP (UTC, no offset).
    // Normalize the public timestamp while retaining the exact source in raw.
    let time = raw["createTime"]
        .as_str()
        .map(|value| {
            if let Ok(time) = chrono::DateTime::parse_from_rfc3339(value) {
                return Ok(time.to_rfc3339());
            }
            chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S")
                .map(|time| time.and_utc().to_rfc3339())
                .map_err(|_| ProviderError::new("mail_invalid_remote_timestamp"))
        })
        .transpose()?;
    let remote_revision = Some(
        Sha256::digest(raw.to_string().as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    );
    let attachments = raw["attList"]
        .as_array()
        .map(|v| {
            v.iter()
                .cloned()
                .map(parse_attachment)
                .collect::<Result<Vec<_>>>()
        })
        .transpose()?
        .unwrap_or_default();
    Ok(RemoteMessage {
        id,
        folder_id: if kind == 0 { "inbox" } else { "sent" }.into(),
        folder_ids: vec![],
        thread_id: None,
        subject: text(&raw, "subject"),
        from,
        to,
        cc: addresses(&raw["cc"]),
        bcc: vec![],
        reply_to: Vec::new(),
        received_at: if kind == 0 { time.clone() } else { None },
        sent_at: if kind == 1 { time } else { None },
        is_read: raw["unread"].as_i64() == Some(1),
        is_draft: false,
        remote_revision,
        body_text: text(&raw, "text"),
        body_html: text(&raw, "content"),
        raw,
        mime: None,
        attachments,
    })
}
pub(super) fn parse_attachment(raw: Value) -> Result<RemoteAttachment> {
    let remote_id = number(&raw, "attId")?.to_string();
    let size = raw["size"]
        .as_u64()
        .filter(|v| *v <= MAX_ATTACHMENT_BYTES as u64)
        .ok_or_else(|| ProviderError::new("mail_remote_attachment_too_large"))?;
    Ok(RemoteAttachment {
        remote_id,
        name: text(&raw, "filename"),
        content_type: text(&raw, "mimeType"),
        byte_length: size,
        bytes: None,
        complete: false,
        reference_url: None,
        raw,
    })
}
