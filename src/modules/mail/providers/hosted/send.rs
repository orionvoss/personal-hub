use super::Hosted;
use crate::modules::mail::providers::{
    Draft, DraftMode, ProviderError, Result, SendAccepted, http,
};
use serde_json::json;

impl Hosted {
    pub(crate) async fn send(
        &self,
        token: &str,
        mode: DraftMode<'_>,
        draft: Draft,
        operation_id: &str,
    ) -> Result<SendAccepted> {
        draft.validate()?;
        let c = Self::credentials(token)?;
        let mut references = vec![];
        if let DraftMode::Reply(id) | DraftMode::ReplyAll(id) | DraftMode::Forward(id) = mode {
            let source = self.message(token, id).await?;
            if let Some(bytes) = source.mime.as_ref()
                && let Some(m) = mail_parser::MessageParser::default().parse(bytes)
                && let Some(id) = m.message_id()
            {
                references.push(format!("<{}>", id.trim_matches(['<', '>'])));
            }
        }
        let addresses = |values: &[crate::modules::mail::providers::Address]| {
            values
                .iter()
                .map(|a| json!({"Name":a.name,"Address":a.address}))
                .collect::<Vec<_>>()
        };
        let domain = c
            .address
            .rsplit_once('@')
            .map(|(_, d)| d)
            .ok_or_else(|| ProviderError::new("mail_invalid_credentials"))?;
        let request = json!({"From":[{"Address":c.address}],"To":addresses(&draft.to),"CC":addresses(&draft.cc),"BCC":addresses(&draft.bcc),"Subject":draft.subject,
            "Text":if draft.body_text.is_empty(){"\n"}else{&draft.body_text},"HTML":draft.body_html,"SaveSent":true,"References":references,
            "MessageID":format!("<hub-{}@{}>",crate::modules::mail::storage::hash_bytes(operation_id.as_bytes()),domain),
            "Extra":{"HubOperation":operation_id}});
        let mut url = self.config.webapi_base.clone();
        url.path_segments_mut()
            .map_err(|_| ProviderError::new("mail_hosted_configuration"))?
            .pop_if_empty()
            .push("Send");
        // Mox's urlencoded parser has Go's 10MiB form limit. Its documented
        // multipart file parts spool attachments instead of inflating JSON with
        // base64. Move the actual bytes into the request rather than cloning.
        let mut form = reqwest::multipart::Form::new().text("request", request.to_string());
        for attachment in draft.attachments {
            let part = reqwest::multipart::Part::bytes(attachment.bytes)
                .file_name(attachment.name)
                .mime_str(&attachment.content_type)
                .map_err(|_| ProviderError::new("mail_invalid_attachment"))?;
            form = form.part("attachedfile", part);
        }
        let response = http::receive(
            self.client
                .post(url)
                .basic_auth(&c.address, Some(&c.password))
                .multipart(form),
            128 * 1024,
            true,
        )
        .await?
        .json(true)?;
        let submissions = response["Submissions"]
            .as_array()
            .ok_or_else(|| ProviderError::new("mail_invalid_remote_response").uncertain())?;
        let mut ids = Vec::new();
        for submission in submissions {
            let id = submission["QueueMsgID"]
                .as_u64()
                .filter(|v| *v > 0)
                .ok_or_else(|| ProviderError::new("mail_invalid_remote_response").uncertain())?;
            ids.push(format!("queue:{id}"));
        }
        if ids.is_empty() {
            return Err(ProviderError::new("mail_invalid_remote_response").uncertain());
        }
        Ok(SendAccepted { remote_ids: ids })
    }
}
