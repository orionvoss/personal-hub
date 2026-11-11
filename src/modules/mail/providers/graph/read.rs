use super::{
    Graph,
    codec::{array, parse_attachment, parse_message},
    http,
};
use crate::modules::mail::providers::*;
use reqwest::{Method, Url};
use std::collections::{BTreeMap, HashSet, VecDeque};
/// Offline validation checks cursor shape; live requests additionally bind it to
/// the installation's configured Graph origin before attaching credentials.
pub(crate) fn valid_cursor_shape(folder_id: &str, link: &str) -> bool {
    let Ok(mut base) = Url::parse(link) else {
        return false;
    };
    let loopback = base
        .host_str()
        .and_then(|s| s.trim_matches(['[', ']']).parse::<std::net::IpAddr>().ok())
        .is_some_and(|ip| ip.is_loopback());
    if base.scheme() != "https" && !(base.scheme() == "http" && loopback && base.port().is_some()) {
        return false;
    }
    base.set_path("/v1.0");
    base.set_query(None);
    base.set_fragment(None);
    http::endpoint(
        &base,
        &["me", "mailFolders", folder_id, "messages", "delta"],
    )
    .is_ok_and(|expected| http::next_url(&base, link, &expected).is_ok())
}

impl Graph {
    pub(crate) async fn folders(&self, token: &str) -> Result<Vec<RemoteFolder>> {
        let mut queue = VecDeque::from([(None, self.url(&["me", "mailFolders"])?)]);
        let mut output = Vec::new();
        let mut seen = HashSet::new();
        let mut pages = 0;
        while let Some((parent, expected)) = queue.pop_front() {
            let mut url = expected.clone();
            url.query_pairs_mut()
                .append_pair("includeHiddenFolders", "true")
                .append_pair("$top", "100");
            let mut links = HashSet::new();
            loop {
                pages += 1;
                if pages > MAX_PAGES || !links.insert(url.as_str().to_owned()) {
                    return Err(ProviderError::new("mail_remote_page_limit"));
                }
                let raw = self.json(Method::GET, url, token, None).await?;
                for item in array(&raw)? {
                    let id = remote_id(item, "id")?;
                    if !seen.insert(id.clone()) || seen.len() > MAX_FOLDERS {
                        return Err(ProviderError::new("mail_remote_folder_limit"));
                    }
                    let count = item["childFolderCount"]
                        .as_u64()
                        .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
                    if count > 0 {
                        queue.push_back((
                            Some(id.clone()),
                            self.url(&["me", "mailFolders", &id, "childFolders"])?,
                        ));
                    }
                    output.push(RemoteFolder {
                        id,
                        parent_id: parent.clone(),
                        name: text(item, "displayName"),
                    });
                }
                match raw["@odata.nextLink"].as_str() {
                    Some(next) => url = http::next_url(&self.config.base, next, &expected)?,
                    None => break,
                }
            }
        }
        Ok(output)
    }
    pub(crate) async fn delta(
        &self,
        token: &str,
        folder_id: &str,
        cursor: Option<&str>,
    ) -> Result<Delta> {
        let expected = self.url(&["me", "mailFolders", folder_id, "messages", "delta"])?;
        let mut url = match cursor {
            Some(cursor) => http::next_url(&self.config.base, cursor, &expected)?,
            None => {
                let mut u = expected.clone();
                u.query_pairs_mut()
                    .append_pair("$select", "id,parentFolderId,changeKey");
                u
            }
        };
        let mut changes: BTreeMap<String, Option<RemoteMessage>> = BTreeMap::new();
        let mut links = HashSet::new();
        let mut bytes = 0usize;
        for _ in 0..MAX_PAGES {
            if !links.insert(url.as_str().to_owned()) {
                return Err(ProviderError::new("mail_remote_pagination_stalled"));
            }
            let raw = self.json(Method::GET, url, token, None).await?;
            bytes = bytes.saturating_add(raw.to_string().len());
            if bytes > MAX_BATCH_BYTES {
                return Err(ProviderError::new("mail_remote_batch_limit"));
            }
            for item in array(&raw)? {
                let id = remote_id(item, "id")?;
                let message = if item.get("@removed").is_some() {
                    None
                } else {
                    Some(parse_message(item.clone(), Some(folder_id))?)
                };
                changes.insert(id, message);
                if changes.len() > MAX_MESSAGES {
                    return Err(ProviderError::new("mail_remote_message_limit"));
                }
            }
            match (
                raw["@odata.nextLink"].as_str(),
                raw["@odata.deltaLink"].as_str(),
            ) {
                (Some(next), None) => url = http::next_url(&self.config.base, next, &expected)?,
                (None, Some(cursor)) => {
                    let cursor = http::next_url(&self.config.base, cursor, &expected)?.to_string();
                    let mut messages = Vec::new();
                    let mut removed = Vec::new();
                    for (id, value) in changes {
                        match value {
                            Some(message) => messages.push(message),
                            None => removed.push(id),
                        }
                    }
                    return Ok(Delta {
                        messages,
                        removed,
                        cursor,
                    });
                }
                _ => return Err(ProviderError::new("mail_invalid_delta_response")),
            }
        }
        Err(ProviderError::new("mail_remote_page_limit"))
    }
    pub(crate) async fn message(&self, token: &str, id: &str) -> Result<RemoteMessage> {
        let raw = self
            .json(Method::GET, self.url(&["me", "messages", id])?, token, None)
            .await?;
        let mut message = parse_message(raw, None)?;
        if message.id != id {
            return Err(ProviderError::new("mail_remote_identity_mismatch"));
        }
        message.mime = Some(
            http::send(
                &self.client,
                Method::GET,
                self.url(&["me", "messages", id, "$value"])?,
                Some((token, true)),
                None,
                MAX_MIME_BYTES,
                true,
            )
            .await?
            .bytes,
        );
        let expected = self.url(&["me", "messages", id, "attachments"])?;
        let mut url = expected.clone();
        // Graph embeds file contentBytes in attachment JSON. One attachment per page
        // bounds that base64 expansion before fetching the canonical raw bytes.
        url.query_pairs_mut().append_pair("$top", "1");
        let mut seen = HashSet::new();
        let mut links = HashSet::new();
        for _ in 0..MAX_PAGES {
            if !links.insert(url.as_str().to_owned()) {
                return Err(ProviderError::new("mail_remote_pagination_stalled"));
            }
            let raw = http::send(
                &self.client,
                Method::GET,
                url,
                Some((token, true)),
                None,
                MAX_ATTACHMENT_BYTES * 2 + 64 * 1024,
                true,
            )
            .await?
            .json(false)?;
            for value in array(&raw)? {
                let mut attachment = parse_attachment(value.clone())?;
                if !seen.insert(attachment.remote_id.clone()) || seen.len() > MAX_REMOTE_ATTACHMENTS
                {
                    return Err(ProviderError::new("mail_remote_attachment_limit"));
                }
                match value["@odata.type"].as_str() {
                    Some("#microsoft.graph.fileAttachment" | "#microsoft.graph.itemAttachment") => {
                        let bytes = http::send(
                            &self.client,
                            Method::GET,
                            self.url(&[
                                "me",
                                "messages",
                                id,
                                "attachments",
                                &attachment.remote_id,
                                "$value",
                            ])?,
                            Some((token, true)),
                            None,
                            MAX_ATTACHMENT_BYTES,
                            true,
                        )
                        .await?
                        .bytes;
                        // Graph size includes metadata for itemAttachment; actual stored length is the downloaded blob.
                        attachment.byte_length = bytes.len() as u64;
                        attachment.bytes = Some(bytes);
                        attachment.complete = true;
                    }
                    Some("#microsoft.graph.referenceAttachment") => {}
                    _ => return Err(ProviderError::new("mail_unsupported_attachment")),
                }
                message.attachments.push(attachment);
                if message.byte_length() > MAX_MESSAGE_BYTES {
                    return Err(ProviderError::new("mail_remote_message_too_large"));
                }
            }
            match raw["@odata.nextLink"].as_str() {
                Some(next) => url = http::next_url(&self.config.base, next, &expected)?,
                None => return Ok(message),
            }
        }
        Err(ProviderError::new("mail_remote_page_limit"))
    }
}
