use super::{Gmail, http};
use crate::modules::mail::providers::*;

const SCOPE: &str = "https://www.googleapis.com/auth/gmail.modify";
impl Gmail {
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
        let mut url = http::endpoint(&self.config.auth_origin, &["o", "oauth2", "v2", "auth"])?;
        url.query_pairs_mut()
            .append_pair("client_id", &self.config.client_id)
            .append_pair("redirect_uri", &self.config.redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", SCOPE)
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("state", state)
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(url.into())
    }
    async fn token(&self, fields: &[(&str, &str)], previous: Option<&str>) -> Result<Tokens> {
        let url = http::endpoint(&self.config.token_origin, &["token"])?;
        let mut encoded = self.config.token_origin.clone();
        {
            let mut pairs = encoded.query_pairs_mut();
            pairs
                .append_pair("client_id", &self.config.client_id)
                .append_pair("client_secret", &self.config.client_secret);
            for (key, value) in fields {
                pairs.append_pair(key, value);
            }
        }
        let request = self
            .client
            .post(url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(encoded.query().unwrap_or_default().to_owned());
        let raw = http::receive(request, 128 * 1024, false)
            .await
            .map_err(|e| {
                if matches!(e.code, "mail_remote_rejected" | "mail_remote_forbidden") {
                    ProviderError::new("mail_authorization_required")
                } else {
                    e
                }
            })?
            .json(false)?;
        let valid = |key: &str| {
            raw[key]
                .as_str()
                .filter(|v| !v.is_empty() && v.len() <= 32768 && !v.chars().any(char::is_control))
                .map(str::to_owned)
        };
        let access_token = valid("access_token")
            .ok_or_else(|| ProviderError::new("mail_invalid_token_response"))?;
        let refresh_token = valid("refresh_token")
            .or_else(|| previous.filter(|v| !v.is_empty()).map(str::to_owned))
            .ok_or_else(|| ProviderError::new("mail_refresh_token_missing"))?;
        if !raw["token_type"]
            .as_str()
            .is_some_and(|v| v.eq_ignore_ascii_case("bearer"))
            || raw["scope"].as_str().is_some_and(|scopes| {
                !scopes
                    .split_whitespace()
                    .any(|s| s == SCOPE || s == "https://mail.google.com/")
            })
        {
            return Err(ProviderError::new("mail_required_permission_missing"));
        }
        let expires = raw["expires_in"]
            .as_i64()
            .filter(|n| (1..=172800).contains(n))
            .ok_or_else(|| ProviderError::new("mail_invalid_token_response"))?;
        Ok(Tokens {
            access_token,
            refresh_token,
            expires_at: crate::modules::mail::oauth::now() + expires,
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
        let raw = self.get(token, &["profile"]).await?;
        let address = remote_id(&raw, "emailAddress")?;
        if !address.contains('@') {
            return Err(ProviderError::new("mail_invalid_remote_identity"));
        }
        Ok(RemoteAccount {
            id: address.to_ascii_lowercase(),
            address,
            name: String::new(),
        })
    }
}
