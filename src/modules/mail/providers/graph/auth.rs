use super::{Graph, http};
use crate::modules::mail::providers::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::Method;
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};

const SCOPES: &str = "offline_access User.Read Mail.ReadWrite Mail.Send";
pub(crate) fn pkce() -> Result<(String, String)> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| ProviderError::new("mail_random_unavailable"))?;
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    Ok((verifier, challenge))
}

impl Graph {
    pub(crate) fn authorization_url(&self, state: &str, challenge: &str) -> Result<String> {
        if state.is_empty()
            || state.len() > 512
            || state.chars().any(char::is_control)
            || challenge.len() != 43
            || !challenge
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(ProviderError::new("mail_invalid_oauth_request"));
        }
        let mut url = http::endpoint(
            &self.config.auth_origin,
            &[&self.config.tenant, "oauth2", "v2.0", "authorize"],
        )?;
        url.query_pairs_mut()
            .append_pair("client_id", &self.config.client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &self.config.redirect_uri)
            .append_pair("response_mode", "query")
            .append_pair("scope", SCOPES)
            .append_pair("state", state)
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(url.into())
    }
    async fn token(
        &self,
        fields: &[(&str, &str)],
        previous_refresh: Option<&str>,
    ) -> Result<Tokens> {
        let url = http::endpoint(
            &self.config.auth_origin,
            &[&self.config.tenant, "oauth2", "v2.0", "token"],
        )?;
        // Query serialization supplies standards compliant form encoding without putting credentials in a request URL.
        let mut form = self.config.auth_origin.clone();
        {
            let mut pairs = form.query_pairs_mut();
            pairs
                .append_pair("client_id", &self.config.client_id)
                .append_pair("client_secret", &self.config.client_secret)
                .append_pair("scope", SCOPES);
            for (key, value) in fields {
                pairs.append_pair(key, value);
            }
        }
        let body = form.query().unwrap_or_default().to_owned();
        let response = http::receive(
            self.client
                .post(url)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(body),
            128 * 1024,
            true,
        )
        .await?;
        let raw = response.json(true)?;
        let access_token = remote_id_token(&raw, "access_token")?;
        if !raw["token_type"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("bearer"))
        {
            return Err(ProviderError::new("mail_invalid_token_response"));
        }
        let refresh_token = match raw["refresh_token"].as_str() {
            Some(_) => remote_id_token(&raw, "refresh_token")?,
            None => previous_refresh
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ProviderError::new("mail_refresh_token_missing"))?
                .to_owned(),
        };
        let expires = raw["expires_in"]
            .as_i64()
            .filter(|v| (1..=172800).contains(v))
            .ok_or_else(|| ProviderError::new("mail_invalid_token_response"))?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| ProviderError::new("mail_clock_invalid"))?
            .as_secs() as i64;
        Ok(Tokens {
            access_token,
            refresh_token,
            expires_at: now + expires,
        })
    }
    pub(crate) async fn exchange_code(&self, code: &str, verifier: &str) -> Result<Tokens> {
        if code.is_empty()
            || code.len() > 32768
            || !(43..=128).contains(&verifier.len())
            || !verifier
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~'))
        {
            return Err(ProviderError::new("mail_invalid_oauth_request"));
        }
        self.token(
            &[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", &self.config.redirect_uri),
                ("code_verifier", verifier),
            ],
            None,
        )
        .await
    }
    pub(crate) async fn refresh(&self, tokens: &Tokens) -> Result<Tokens> {
        if tokens.refresh_token.is_empty() || tokens.refresh_token.len() > 32768 {
            return Err(ProviderError::new("mail_authorization_required"));
        }
        self.token(
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", &tokens.refresh_token),
            ],
            Some(&tokens.refresh_token),
        )
        .await
    }
    pub(crate) async fn identity(&self, token: &str) -> Result<RemoteAccount> {
        let raw = self
            .json(Method::GET, self.url(&["me"])?, token, None)
            .await?;
        let address = raw["mail"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| raw["userPrincipalName"].as_str())
            .filter(|s| s.contains('@'))
            .ok_or_else(|| ProviderError::new("mail_invalid_remote_identity"))?
            .to_owned();
        Ok(RemoteAccount {
            id: remote_id(&raw, "id")?,
            address,
            name: text(&raw, "displayName"),
        })
    }
}
fn remote_id_token(raw: &Value, key: &str) -> Result<String> {
    let token = raw[key]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 32768 && !s.chars().any(char::is_control))
        .ok_or_else(|| ProviderError::new("mail_invalid_token_response"))?;
    Ok(token.to_owned())
}
