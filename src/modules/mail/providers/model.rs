//! Shared provider request and response data; these are not synchronized mailbox objects.
use super::{MAX_ATTACHMENTS, MAX_BODY_BYTES, MAX_UPLOAD_BYTES, ProviderError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Address {
    pub(crate) name: String,
    pub(crate) address: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Upload {
    pub(crate) name: String,
    pub(crate) content_type: String,
    pub(crate) bytes: Vec<u8>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Draft {
    pub(crate) subject: String,
    pub(crate) body_text: String,
    pub(crate) body_html: String,
    pub(crate) to: Vec<Address>,
    pub(crate) cc: Vec<Address>,
    pub(crate) bcc: Vec<Address>,
    pub(crate) attachments: Vec<Upload>,
}
impl Draft {
    pub(crate) fn validate(&self) -> Result<()> {
        if self.subject.len() > 1024
            || self
                .subject
                .chars()
                .any(|c| matches!(c, '\r' | '\n' | '\0'))
            || self.body_text.len().saturating_add(self.body_html.len()) > MAX_BODY_BYTES
            || self.to.len() + self.cc.len() + self.bcc.len() > 100
            || self.attachments.len() > MAX_ATTACHMENTS
            || self.to.iter().chain(&self.cc).chain(&self.bcc).any(|a| {
                a.address.is_empty()
                    || a.address.len() > 320
                    || !a.address.contains('@')
                    || a.address.chars().any(char::is_control)
                    || a.name.len() > 512
                    || a.name.chars().any(char::is_control)
            })
            || self.attachments.iter().any(|a| {
                a.bytes.len() > MAX_UPLOAD_BYTES
                    || a.name.is_empty()
                    || a.name.len() > 255
                    || a.name.chars().any(char::is_control)
                    || a.content_type.len() > 255
                    || a.content_type.chars().any(char::is_control)
            })
        {
            return Err(ProviderError::new("mail_invalid_draft"));
        }
        Ok(())
    }
}
pub(crate) enum DraftMode<'a> {
    New,
    Reply(&'a str),
    ReplyAll(&'a str),
    Forward(&'a str),
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Tokens {
    pub(crate) access_token: String,
    pub(crate) refresh_token: String,
    pub(crate) expires_at: i64,
}
#[derive(Clone)]
pub(crate) struct RemoteAccount {
    pub(crate) id: String,
    pub(crate) address: String,
    pub(crate) name: String,
}
#[derive(Clone)]
pub(crate) struct RemoteFolder {
    pub(crate) id: String,
    pub(crate) parent_id: Option<String>,
    pub(crate) name: String,
}
#[derive(Clone)]
pub(crate) struct RemoteAttachment {
    pub(crate) remote_id: String,
    pub(crate) name: String,
    pub(crate) content_type: String,
    pub(crate) byte_length: u64,
    pub(crate) bytes: Option<Vec<u8>>,
    pub(crate) complete: bool,
    pub(crate) reference_url: Option<String>,
    pub(crate) raw: Value,
}
#[derive(Clone)]
pub(crate) struct RemoteMessage {
    pub(crate) id: String,
    pub(crate) folder_id: String,
    pub(crate) folder_ids: Vec<String>,
    pub(crate) thread_id: Option<String>,
    pub(crate) subject: String,
    pub(crate) from: Option<Address>,
    pub(crate) to: Vec<Address>,
    pub(crate) cc: Vec<Address>,
    pub(crate) reply_to: Vec<Address>,
    pub(crate) bcc: Vec<Address>,
    pub(crate) received_at: Option<String>,
    pub(crate) sent_at: Option<String>,
    pub(crate) is_read: bool,
    pub(crate) is_draft: bool,
    pub(crate) remote_revision: Option<String>,
    pub(crate) body_text: String,
    pub(crate) body_html: String,
    pub(crate) raw: Value,
    pub(crate) mime: Option<Vec<u8>>,
    pub(crate) attachments: Vec<RemoteAttachment>,
}
impl RemoteMessage {
    pub(crate) fn byte_length(&self) -> usize {
        self.raw.to_string().len()
            + self.mime.as_ref().map_or(0, Vec::len)
            + self
                .attachments
                .iter()
                .map(|a| a.bytes.as_ref().map_or(0, Vec::len))
                .sum::<usize>()
    }
}
pub(crate) struct Delta {
    pub(crate) messages: Vec<RemoteMessage>,
    pub(crate) removed: Vec<String>,
    pub(crate) cursor: String,
}
pub(crate) struct MailboxSnapshot {
    pub(crate) folders: Vec<RemoteFolder>,
    pub(crate) messages: Vec<RemoteMessage>,
}
pub(crate) struct SendAccepted {
    pub(crate) remote_ids: Vec<String>,
}
