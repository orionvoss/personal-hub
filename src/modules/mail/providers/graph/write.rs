use super::{
    Graph,
    codec::{draft_body, parse_attachment, parse_message},
    http,
};
use crate::modules::mail::providers::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::Method;
use serde_json::json;

impl Graph {
    pub(crate) async fn create_draft(
        &self,
        token: &str,
        mode: DraftMode<'_>,
        draft: &Draft,
    ) -> Result<RemoteMessage> {
        draft.validate()?;
        let (url, body) = match mode {
            DraftMode::New => (self.url(&["me", "messages"])?, draft_body(draft)),
            DraftMode::Reply(id) => (self.url(&["me", "messages", id, "createReply"])?, json!({})),
            DraftMode::ReplyAll(id) => (
                self.url(&["me", "messages", id, "createReplyAll"])?,
                json!({}),
            ),
            DraftMode::Forward(id) => (
                self.url(&["me", "messages", id, "createForward"])?,
                json!({}),
            ),
        };
        let raw = self.json(Method::POST, url, token, Some(&body)).await?;
        parse_message(raw, None).map_err(ProviderError::uncertain)
    }
    pub(crate) async fn patch_draft(
        &self,
        token: &str,
        id: &str,
        draft: &Draft,
    ) -> Result<RemoteMessage> {
        draft.validate()?;
        let raw = self
            .json(
                Method::PATCH,
                self.url(&["me", "messages", id])?,
                token,
                Some(&draft_body(draft)),
            )
            .await?;
        let message = parse_message(raw, None).map_err(ProviderError::uncertain)?;
        if message.id != id {
            return Err(ProviderError::new("mail_remote_identity_mismatch").uncertain());
        }
        Ok(message)
    }
    pub(crate) async fn upload_attachment(
        &self,
        token: &str,
        id: &str,
        upload: &Upload,
    ) -> Result<RemoteAttachment> {
        if upload.bytes.len() > MAX_UPLOAD_BYTES
            || upload.name.is_empty()
            || upload.name.len() > 255
            || upload.name.chars().any(char::is_control)
            || upload.content_type.len() > 255
            || upload.content_type.chars().any(char::is_control)
        {
            return Err(ProviderError::new("mail_invalid_attachment"));
        }
        let body = json!({"@odata.type":"#microsoft.graph.fileAttachment","name":upload.name,"contentType":upload.content_type,"contentBytes":STANDARD.encode(&upload.bytes)});
        let raw = self
            .json(
                Method::POST,
                self.url(&["me", "messages", id, "attachments"])?,
                token,
                Some(&body),
            )
            .await?;
        parse_attachment(raw).map_err(ProviderError::uncertain)
    }
    pub(crate) async fn delete_attachment(
        &self,
        token: &str,
        id: &str,
        attachment_id: &str,
    ) -> Result<()> {
        http::send(
            &self.client,
            Method::DELETE,
            self.url(&["me", "messages", id, "attachments", attachment_id])?,
            Some((token, true)),
            None,
            MAX_JSON_BYTES,
            true,
        )
        .await?;
        Ok(())
    }
    pub(crate) async fn send(&self, token: &str, id: &str) -> Result<SendAccepted> {
        let response = http::send(
            &self.client,
            Method::POST,
            self.url(&["me", "messages", id, "send"])?,
            Some((token, true)),
            None,
            MAX_JSON_BYTES,
            true,
        )
        .await?;
        if response.status != 202 {
            return Err(ProviderError::new("mail_send_response_uncertain").uncertain());
        }
        Ok(SendAccepted {
            remote_ids: vec![id.to_owned()],
        })
    }
    pub(crate) async fn set_read(
        &self,
        token: &str,
        id: &str,
        is_read: bool,
    ) -> Result<RemoteMessage> {
        let raw = self
            .json(
                Method::PATCH,
                self.url(&["me", "messages", id])?,
                token,
                Some(&json!({"isRead":is_read})),
            )
            .await?;
        parse_message(raw, None).map_err(ProviderError::uncertain)
    }
    pub(crate) async fn move_message(
        &self,
        token: &str,
        id: &str,
        folder_id: &str,
    ) -> Result<RemoteMessage> {
        let raw = self
            .json(
                Method::POST,
                self.url(&["me", "messages", id, "move"])?,
                token,
                Some(&json!({"destinationId":folder_id})),
            )
            .await?;
        parse_message(raw, None).map_err(ProviderError::uncertain)
    }
    pub(crate) async fn delete(&self, token: &str, id: &str, permanent: bool) -> Result<()> {
        if permanent {
            http::send(
                &self.client,
                Method::POST,
                self.url(&["me", "messages", id, "permanentDelete"])?,
                Some((token, true)),
                None,
                MAX_JSON_BYTES,
                true,
            )
            .await?;
        } else {
            self.move_message(token, id, "deleteditems").await?;
        }
        Ok(())
    }
}
