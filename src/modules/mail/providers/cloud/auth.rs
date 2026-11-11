use super::{Cloud, codec::number};
use crate::modules::mail::providers::*;
use reqwest::Method;
use serde_json::json;
use std::collections::HashSet;

impl Cloud {
    pub(crate) async fn login(&self, email: &str, password: &str) -> Result<String> {
        if email.is_empty() || email.len() > 320 || password.is_empty() || password.len() > 16384 {
            return Err(ProviderError::new("mail_invalid_credentials"));
        }
        let data = self
            .api(
                Method::POST,
                self.url(&["login"])?,
                None,
                Some(&json!({"email":email,"password":password})),
            )
            .await?;
        let token = data["token"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 32768 && !s.chars().any(char::is_control))
            .ok_or_else(|| ProviderError::new("mail_invalid_token_response"))?;
        Ok(token.to_owned())
    }
    pub(crate) async fn accounts(&self, token: &str) -> Result<Vec<RemoteAccount>> {
        let mut output = Vec::new();
        let mut previous: Option<(i64, i64)> = None;
        let mut seen = HashSet::new();
        for _ in 0..MAX_PAGES {
            let mut url = self.url(&["account", "list"])?;
            url.query_pairs_mut().append_pair("size", "30");
            if let Some((sort, id)) = previous {
                url.query_pairs_mut()
                    .append_pair("lastSort", &sort.to_string())
                    .append_pair("accountId", &id.to_string());
            }
            let raw = self.api(Method::GET, url, Some(token), None).await?;
            let list = raw
                .as_array()
                .filter(|v| v.len() <= 30)
                .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
            for value in list {
                let id = number(value, "accountId")?;
                let sort = value["sort"]
                    .as_i64()
                    .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
                if previous.is_some_and(|(s, i)| sort > s || (sort == s && id <= i))
                    || !seen.insert(id)
                {
                    return Err(ProviderError::new("mail_remote_pagination_stalled"));
                }
                let address = value["email"]
                    .as_str()
                    .filter(|s| s.contains('@'))
                    .ok_or_else(|| ProviderError::new("mail_invalid_remote_identity"))?
                    .to_owned();
                output.push(RemoteAccount {
                    id: id.to_string(),
                    address,
                    name: text(value, "name"),
                });
                previous = Some((sort, id));
                if output.len() > MAX_MESSAGES {
                    return Err(ProviderError::new("mail_remote_account_limit"));
                }
            }
            if list.len() < 30 {
                return Ok(output);
            }
        }
        Err(ProviderError::new("mail_remote_page_limit"))
    }
}
