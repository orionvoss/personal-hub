use super::{
    Cloud,
    codec::{id_number, number},
};
use crate::modules::mail::providers::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::Method;
use serde_json::{Value, json};

impl Cloud {
    pub(crate) async fn send(
        &self,
        token: &str,
        account_id: &str,
        name: &str,
        mode: DraftMode<'_>,
        draft: &Draft,
    ) -> Result<SendAccepted> {
        draft.validate()?;
        if !draft.cc.is_empty() || !draft.bcc.is_empty() {
            return Err(ProviderError::new("mail_cloud_cc_bcc_unsupported"));
        }
        if draft.to.is_empty() || name.len() > 512 || name.chars().any(char::is_control) {
            return Err(ProviderError::new("mail_invalid_draft"));
        }
        let account_id = id_number(account_id)?;
        let (send_type, email_id) = match mode {
            DraftMode::New => ("send", None),
            DraftMode::Reply(id) | DraftMode::ReplyAll(id) => ("reply", Some(id_number(id)?)),
            DraftMode::Forward(_) => ("forward", None),
        };
        let body = send_body(account_id, name, send_type, email_id, draft);
        // This API may return failure after delivery when storing sent copies/attachments; all send errors require reconciliation.
        let raw = self
            .api(
                Method::POST,
                self.url(&["email", "send"])?,
                Some(token),
                Some(&body),
            )
            .await
            .map_err(ProviderError::uncertain)?;
        let list = raw
            .as_array()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| ProviderError::new("mail_send_response_uncertain").uncertain())?;
        let mut remote_ids = Vec::new();
        for message in list {
            let id = number(message, "emailId").map_err(ProviderError::uncertain)?;
            if number(message, "accountId").map_err(ProviderError::uncertain)? != account_id {
                return Err(ProviderError::new("mail_remote_identity_mismatch").uncertain());
            }
            remote_ids.push(id.to_string());
        }
        Ok(SendAccepted { remote_ids })
    }
    pub(crate) async fn set_read(&self, token: &str, id: &str, is_read: bool) -> Result<()> {
        if !is_read {
            return Err(ProviderError::new("mail_cloud_unread_unsupported"));
        }
        self.api(
            Method::PUT,
            self.url(&["email", "read"])?,
            Some(token),
            Some(&json!({"emailIds":[id_number(id)?]})),
        )
        .await?;
        Ok(())
    }
    pub(crate) async fn delete(&self, token: &str, id: &str) -> Result<()> {
        let mut url = self.url(&["email", "delete"])?;
        url.query_pairs_mut()
            .append_pair("emailIds", &id_number(id)?.to_string());
        self.api(Method::DELETE, url, Some(token), None).await?;
        Ok(())
    }
}

fn send_body(
    account_id: i64,
    name: &str,
    send_type: &str,
    email_id: Option<i64>,
    draft: &Draft,
) -> Value {
    let attachments:Vec<_>=draft.attachments.iter().map(|a|json!({"filename":a.name,"type":a.content_type,"content":STANDARD.encode(&a.bytes)})).collect();
    let mut body = json!({"accountId":account_id,"name":name,"sendType":send_type,"emailId":email_id,"receiveEmail":draft.to.iter().map(|a|&a.address).collect::<Vec<_>>(),"subject":draft.subject,"text":draft.body_text,"content":draft.body_html});
    body["attachments"] = Value::Array(attachments);
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mail_cloud_send_body_preserves_attachment_bytes_and_protocol_fields() {
        let draft = Draft {
            subject: "Source subject".into(),
            body_text: "Text\nbody".into(),
            body_html: "<p>HTML</p>".into(),
            to: vec![Address {
                name: "Receiver".into(),
                address: "recipient@example.test".into(),
            }],
            cc: vec![],
            bcc: vec![],
            attachments: vec![Upload {
                name: "中文.bin".into(),
                content_type: "application/octet-stream".into(),
                bytes: vec![0, 1, 255, 10],
            }],
        };
        let body = send_body(11, "Sender", "reply", Some(7), &draft);
        let expected = json!({"accountId":11,"name":"Sender","sendType":"reply","emailId":7,
            "receiveEmail":["recipient@example.test"],"subject":"Source subject","text":"Text\nbody",
            "content":"<p>HTML</p>","attachments":[{"filename":"中文.bin","type":"application/octet-stream","content":"AAH/Cg=="}]});
        assert_eq!(
            serde_json::to_vec(&body).unwrap(),
            serde_json::to_vec(&expected).unwrap()
        );
        assert_eq!(
            STANDARD
                .decode(body["attachments"][0]["content"].as_str().unwrap())
                .unwrap(),
            draft.attachments[0].bytes
        );
    }
}
