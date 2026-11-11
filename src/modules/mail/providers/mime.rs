//! Shared RFC 5322/MIME handling for Gmail and the local mailbox service.
use super::*;
use mail_builder::MessageBuilder;
use mail_parser::{AddressList, MessageParser};
use serde_json::json;

pub(crate) struct ReplyHeaders {
    pub(crate) message_id: String,
    pub(crate) references: Vec<String>,
}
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
pub(crate) fn reply_headers(bytes: &[u8]) -> Result<ReplyHeaders> {
    let message = MessageParser::default()
        .parse(bytes)
        .ok_or_else(|| ProviderError::new("mail_invalid_mime"))?;
    let message_id = message
        .message_id()
        .filter(|s| valid_message_id(s))
        .ok_or_else(|| ProviderError::new("mail_reply_message_id_missing"))?
        .to_owned();
    let mut references = message
        .references()
        .map(|r| {
            r.iter()
                .filter(|s| valid_message_id(s))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    // Bound header growth on long threads while preserving the original root and recent parents.
    if references.len() > 48 {
        references.drain(1..references.len() - 47);
    }
    if references.last() != Some(&message_id) {
        references.push(message_id.clone());
    }
    Ok(ReplyHeaders {
        message_id,
        references,
    })
}
fn valid_message_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 998
        && !value
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '<' | '>'))
}
fn valid_address(value: &str) -> bool {
    value.len() <= 320
        && value.split('@').count() == 2
        && !value.starts_with('@')
        && !value.ends_with('@')
        && !value
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "<>(),;:\"\\".contains(c))
}
pub(crate) fn build(
    draft: &Draft,
    from: &Address,
    reply: Option<&ReplyHeaders>,
    include_bcc: bool,
) -> Result<Vec<u8>> {
    draft.validate()?;
    if !valid_address(&from.address)
        || from.name.chars().any(char::is_control)
        || draft
            .to
            .iter()
            .chain(&draft.cc)
            .chain(&draft.bcc)
            .any(|a| !valid_address(&a.address))
        || draft.attachments.iter().any(|a| {
            !a.content_type.contains('/')
                || !a
                    .content_type
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-/".contains(&b))
        })
    {
        return Err(ProviderError::new("mail_invalid_draft"));
    }
    let recipient = |list: &[Address]| {
        list.iter()
            .map(|a| (a.name.clone(), a.address.clone()))
            .collect::<Vec<_>>()
    };
    let mut builder = MessageBuilder::new()
        .from((from.name.clone(), from.address.clone()))
        .subject(draft.subject.as_str())
        .text_body(draft.body_text.as_str());
    if !draft.to.is_empty() {
        builder = builder.to(recipient(&draft.to));
    }
    if !draft.cc.is_empty() {
        builder = builder.cc(recipient(&draft.cc));
    }
    if include_bcc && !draft.bcc.is_empty() {
        builder = builder.bcc(recipient(&draft.bcc));
    }
    if !draft.body_html.is_empty() {
        builder = builder.html_body(draft.body_html.as_str());
    }
    if let Some(reply) = reply {
        builder = builder
            .in_reply_to(reply.message_id.clone())
            .references(reply.references.clone());
    }
    for part in &draft.attachments {
        builder = builder.attachment(
            part.content_type.as_str(),
            part.name.as_str(),
            part.bytes.as_slice(),
        );
    }
    let bytes = builder
        .write_to_vec()
        .map_err(|_| ProviderError::new("mail_mime_build_failed"))?;
    if bytes.len() > MAX_MIME_BYTES {
        return Err(ProviderError::new("mail_remote_content_too_large"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mime_maximum_supported_attachments_fit_sent_copy_limits() {
        let address = Address {
            name: String::new(),
            address: "owner@example.test".into(),
        };
        let draft = Draft {
            subject: "Maximum supported attachment set".into(),
            body_text: "Synthetic data".into(),
            body_html: String::new(),
            to: vec![address.clone()],
            cc: vec![],
            bcc: vec![],
            attachments: (0..MAX_ATTACHMENTS)
                .map(|i| Upload {
                    name: format!("part-{i}.bin"),
                    content_type: "application/octet-stream".into(),
                    bytes: vec![i as u8; MAX_UPLOAD_BYTES],
                })
                .collect(),
        };
        let wire = build(&draft, &address, None, true).unwrap();
        // The old 25 MiB MIME ceiling could not store an otherwise valid send.
        assert!(wire.len() > 25 * 1024 * 1024);
        assert!(wire.len() <= MAX_MIME_BYTES && wire.len() <= 32 * 1024 * 1024);
        assert!(wire.len() + MAX_ATTACHMENTS * MAX_UPLOAD_BYTES <= MAX_MESSAGE_BYTES);
        let parsed = MessageParser::default().parse(&wire).unwrap();
        assert_eq!(parsed.attachments().count(), MAX_ATTACHMENTS);
        for (part, original) in parsed.attachments().zip(&draft.attachments) {
            let (decoded, problems) = part.decoded_checked();
            assert!(problems.is_empty());
            assert_eq!(decoded.as_ref(), original.bytes.as_slice());
        }
    }
    #[test]
    fn mime_roundtrip_preserves_unicode_bcc_reply_and_binary_attachment() {
        let draft = Draft {
            subject: "中文主题".into(),
            body_text: "正文\nSecond line".into(),
            body_html: String::new(),
            to: vec![Address {
                name: "Doe, Jane".into(),
                address: "jane@example.test".into(),
            }],
            cc: vec![Address {
                name: "抄送".into(),
                address: "cc@example.test".into(),
            }],
            bcc: vec![Address {
                name: String::new(),
                address: "private@example.test".into(),
            }],
            attachments: vec![Upload {
                name: "附件.bin".into(),
                content_type: "application/octet-stream".into(),
                bytes: vec![0, 1, 2, 255],
            }],
        };
        let reply = ReplyHeaders {
            message_id: "source@example.test".into(),
            references: vec!["root@example.test".into(), "source@example.test".into()],
        };
        let bytes = build(
            &draft,
            &Address {
                name: "Me".into(),
                address: "me@example.test".into(),
            },
            Some(&reply),
            true,
        )
        .unwrap();
        let parsed = MessageParser::default().parse(&bytes).unwrap();
        assert_eq!(parsed.subject(), Some("中文主题"));
        assert_eq!(
            parsed.to().unwrap().first().unwrap().name(),
            Some("Doe, Jane")
        );
        assert!(parsed.bcc().unwrap().contains("private@example.test"));
        assert_eq!(
            parsed.attachments().next().unwrap().decoded().as_ref(),
            &[0, 1, 2, 255]
        );
        assert_eq!(
            parsed.attachments().next().unwrap().attachment_name(),
            Some("附件.bin")
        );
        assert_eq!(
            parsed.in_reply_to().unwrap().iter().collect::<Vec<_>>(),
            vec!["source@example.test"]
        );
        let no_bcc = build(
            &draft,
            &Address {
                name: String::new(),
                address: "me@example.test".into(),
            },
            None,
            false,
        )
        .unwrap();
        assert!(
            MessageParser::default()
                .parse(&no_bcc)
                .unwrap()
                .bcc()
                .is_none()
        );
    }
    #[test]
    fn mime_rejects_address_and_content_type_header_injection() {
        let mut draft = Draft {
            subject: "safe".into(),
            body_text: String::new(),
            body_html: String::new(),
            to: vec![Address {
                name: String::new(),
                address: "a@example.test>,<b@example.test".into(),
            }],
            cc: vec![],
            bcc: vec![],
            attachments: vec![],
        };
        let from = Address {
            name: String::new(),
            address: "me@example.test".into(),
        };
        assert!(build(&draft, &from, None, true).is_err());
        draft.to[0].address = "a@example.test".into();
        draft.attachments.push(Upload {
            name: "a.bin".into(),
            content_type: "text/plain; injected=value".into(),
            bytes: vec![0],
        });
        assert!(build(&draft, &from, None, true).is_err());
    }
}
