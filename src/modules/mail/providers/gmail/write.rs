use super::{ALL_MAIL, Gmail};
use crate::modules::mail::providers::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::Method;
use serde_json::json;

pub(crate) struct RemoteDraft {
    pub(crate) id: String,
    pub(crate) message: RemoteMessage,
}
impl Gmail {
    pub(crate) async fn draft(&self, token: &str, id: &str) -> Result<RemoteDraft> {
        let raw = self.get(token, &["drafts", id]).await?;
        if remote_id(&raw, "id")? != id {
            return Err(ProviderError::new("mail_remote_identity_mismatch"));
        }
        let message = self
            .message(token, &remote_id(&raw["message"], "id")?)
            .await?;
        if !message.is_draft {
            return Err(ProviderError::new("mail_source_changed"));
        }
        Ok(RemoteDraft {
            id: id.into(),
            message,
        })
    }
    pub(crate) async fn save_draft(
        &self,
        token: &str,
        id: Option<&str>,
        from: &Address,
        mode: DraftMode<'_>,
        draft: &Draft,
    ) -> Result<RemoteDraft> {
        draft.validate()?;
        let source = match mode {
            DraftMode::Reply(id) | DraftMode::ReplyAll(id) => Some(self.message(token, id).await?),
            DraftMode::New | DraftMode::Forward(_) => None,
        };
        let reply = source
            .as_ref()
            .and_then(|s| s.mime.as_ref())
            .map(|bytes| super::super::mime::reply_headers(bytes))
            .transpose()?;
        let mime = super::super::mime::build(draft, from, reply.as_ref(), true)?;
        let mut message = json!({"raw":URL_SAFE_NO_PAD.encode(mime)});
        if let Some(source) = source.as_ref()
            && mail_parser::thread_name(&source.subject) == mail_parser::thread_name(&draft.subject)
            && let Some(thread) = &source.thread_id
        {
            message["threadId"] = json!(thread);
        }
        let (method, url) = match id {
            Some(id) => (Method::PUT, self.url(&["drafts", id])?),
            None => (Method::POST, self.url(&["drafts"])?),
        };
        let raw = self
            .json(
                method,
                url,
                token,
                Some(&json!({"message":message})),
                MAX_JSON_BYTES,
            )
            .await?;
        let remote = remote_id(&raw, "id").map_err(ProviderError::uncertain)?;
        self.draft(token, &remote)
            .await
            .map_err(ProviderError::uncertain)
    }
    pub(crate) async fn send(&self, token: &str, id: &str) -> Result<SendAccepted> {
        let raw = self
            .json(
                Method::POST,
                self.url(&["drafts", "send"])?,
                token,
                Some(&json!({"id":id})),
                MAX_JSON_BYTES,
            )
            .await?;
        Ok(SendAccepted {
            remote_ids: vec![remote_id(&raw, "id").map_err(ProviderError::uncertain)?],
        })
    }
    async fn labels(&self, token: &str, id: &str, add: &[&str], remove: &[&str]) -> Result<()> {
        self.json(
            Method::POST,
            self.url(&["messages", id, "modify"])?,
            token,
            Some(&json!({"addLabelIds":add,"removeLabelIds":remove})),
            MAX_JSON_BYTES,
        )
        .await?;
        Ok(())
    }
    pub(crate) async fn set_read(&self, token: &str, id: &str, read: bool) -> Result<()> {
        if read {
            self.labels(token, id, &[], &["UNREAD"]).await
        } else {
            self.labels(token, id, &["UNREAD"], &[]).await
        }
    }
    pub(crate) async fn move_message(&self, token: &str, id: &str, target: &str) -> Result<()> {
        match target {
            ALL_MAIL => self.labels(token, id, &[], &["INBOX"]).await,
            "TRASH" => self.trash(token, id).await,
            "INBOX" => {
                if self
                    .message(token, id)
                    .await?
                    .folder_ids
                    .iter()
                    .any(|label| label == "TRASH")
                {
                    self.json(
                        Method::POST,
                        self.url(&["messages", id, "untrash"])?,
                        token,
                        None,
                        MAX_JSON_BYTES,
                    )
                    .await?;
                }
                self.labels(token, id, &["INBOX"], &["SPAM"])
                    .await
                    .map_err(ProviderError::uncertain)
            }
            "SPAM" => self.labels(token, id, &["SPAM"], &["INBOX"]).await,
            value if value.starts_with("Label_") => self.labels(token, id, &[value], &[]).await,
            _ => Err(ProviderError::new("mail_capability_unavailable")),
        }
    }
    pub(crate) async fn trash(&self, token: &str, id: &str) -> Result<()> {
        self.json(
            Method::POST,
            self.url(&["messages", id, "trash"])?,
            token,
            None,
            MAX_JSON_BYTES,
        )
        .await?;
        Ok(())
    }
}
