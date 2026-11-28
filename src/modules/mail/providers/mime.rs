//! Shared RFC 5322/MIME handling for Gmail and the local mailbox service.
use super::*;
use mail_parser::{AddressList, MessageParser};
use serde_json::json;

fn addresses(values: Option<AddressList<'_>>) -> Vec<Address> {
    values
        .map(|list| {
            list.mailboxes()
                .filter_map(|m| {
                    m.address().map(|address| Address {
                        name: m.name().unwrap_or_default().into(),
                        address: address.into(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}
pub(crate) fn hydrate(bytes: &[u8], output: &mut RemoteMessage) -> Result<()> {
    if bytes.len() > MAX_MIME_BYTES {
        return Err(ProviderError::new("mail_remote_content_too_large"));
    }
    let message = MessageParser::default()
        .parse(bytes)
        .ok_or_else(|| ProviderError::new("mail_invalid_mime"))?;
    output.subject = message.subject().unwrap_or_default().into();
    output.from = addresses(message.from()).into_iter().next();
    output.to = addresses(message.to());
    output.cc = addresses(message.cc());
    output.bcc = addresses(message.bcc());
    output.reply_to = addresses(message.reply_to());
    output.body_text = message
        .text_bodies()
        .map(|s| s.into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    output.body_html = message
        .html_body()
        .filter(|part| matches!(part.kind(), mail_parser::PartKind::Html))
        .filter_map(|part| part.text())
        .map(|s| s.into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    let mut attachments = Vec::new();
    let mut total = bytes.len();
    for (index, part) in message.attachments().enumerate() {
        if index >= MAX_REMOTE_ATTACHMENTS || part.decoded_len() > MAX_ATTACHMENT_BYTES {
            return Err(ProviderError::new("mail_remote_attachment_limit"));
        }
        let (decoded, problems) = part.decoded_checked();
        if !problems.is_empty() {
            return Err(ProviderError::new("mail_invalid_attachment_encoding"));
        }
        total = total.saturating_add(decoded.len());
        if total > MAX_MESSAGE_BYTES {
            return Err(ProviderError::new("mail_remote_message_too_large"));
        }
        let content_type = part
            .content_type()
            .map(|c| match c.subtype() {
                Some(subtype) => format!("{}/{subtype}", c.ctype()),
                None => c.ctype().into(),
            })
            .unwrap_or_else(|| "application/octet-stream".into());
        let name = part
            .attachment_name()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("attachment-{}", index + 1));
        attachments.push(RemoteAttachment {
            remote_id: format!("mime-part-{}", part.id()),
            name: name.clone(),
            content_type: content_type.clone(),
            byte_length: decoded.len() as u64,
            bytes: Some(decoded.into_owned()),
            complete: true,
            reference_url: None,
            raw: json!({"mime_part":part.id(),"name":name,"content_type":content_type}),
        });
    }
    output.attachments = attachments;
    output.mime = Some(bytes.to_vec());
    Ok(())
}
