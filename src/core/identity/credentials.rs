use super::valid_id;
use crate::core::http::ApiError;
use axum::http::{
    HeaderMap,
    header::{AUTHORIZATION, COOKIE},
};
use sha2::{Digest, Sha256};

// Neither Debug nor Serialize: credentials must never appear in diagnostics.
pub(crate) struct Credential {
    pub(super) device_id: String,
    pub(super) digest: [u8; 32],
    pub(super) program: bool,
    pub(super) csrf: Option<String>,
    pub(super) discovery: bool,
    pub(super) context: Option<(String, [u8; 32])>,
}

pub(super) fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

impl Credential {
    pub(crate) fn from_headers(headers: &HeaderMap) -> Result<Self, ApiError> {
        Self::parse(headers, false)
    }
    pub(super) fn discovery(headers: &HeaderMap) -> Result<Self, ApiError> {
        Self::parse(headers, true)
    }
    fn parse(headers: &HeaderMap, discovery: bool) -> Result<Self, ApiError> {
        let authorizations: Vec<_> = headers.get_all(AUTHORIZATION).iter().collect();
        let cookies: Vec<_> = headers
            .get_all(COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .filter_map(|v| v.trim().split_once('='))
            .filter(|(name, _)| matches!(*name, "phub_session" | "__Host-phub_session"))
            .map(|(_, value)| value)
            .collect();
        let (program, token) = match (authorizations.as_slice(), cookies.as_slice()) {
            ([value], []) => {
                let (scheme, token) = value
                    .to_str()
                    .map_err(|_| ApiError::unauthorized())?
                    .split_once(' ')
                    .ok_or_else(ApiError::unauthorized)?;
                if !scheme.eq_ignore_ascii_case("Bearer") {
                    return Err(ApiError::unauthorized());
                }
                (true, token)
            }
            ([], [value]) => (false, *value),
            _ => return Err(ApiError::unauthorized()),
        };
        if headers
            .get("sec-fetch-site")
            .is_some_and(|v| v == "cross-site")
        {
            return Err(ApiError::unauthorized());
        }
        let csrf_values: Vec<_> = headers.get_all("x-personal-hub-csrf").iter().collect();
        let csrf = match csrf_values.as_slice() {
            [v] => Some(v.to_str().map_err(|_| ApiError::unauthorized())?.to_owned()),
            [] => None,
            _ => return Err(ApiError::unauthorized()),
        };
        if !program && !discovery && csrf.is_none() {
            return Err(ApiError::unauthorized());
        }
        let context = match (
            headers.get("x-personal-hub-client"),
            headers.get("x-personal-hub-client-proof"),
        ) {
            (None, None) => None,
            (Some(id), Some(proof)) if !program => {
                let id = id.to_str().map_err(|_| ApiError::unauthorized())?;
                let proof = proof.to_str().map_err(|_| ApiError::unauthorized())?;
                if !valid_id(id)
                    || !crate::core::sync::valid_generation(proof)
                    || headers.get_all("x-personal-hub-client").iter().count() != 1
                    || headers
                        .get_all("x-personal-hub-client-proof")
                        .iter()
                        .count()
                        != 1
                {
                    return Err(ApiError::unauthorized());
                }
                Some((id.to_owned(), digest(&format!("client-v1\0{id}\0{proof}"))))
            }
            _ => return Err(ApiError::unauthorized()),
        };
        let mut parts = token.split('.');
        let prefix = parts.next();
        let device_id = parts.next().ok_or_else(ApiError::unauthorized)?;
        let secret = parts.next().ok_or_else(ApiError::unauthorized)?;
        if prefix != Some("phub2")
            || !valid_id(device_id)
            || secret.len() != 64
            || !secret
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || parts.next().is_some()
        {
            return Err(ApiError::unauthorized());
        }
        Ok(Self {
            device_id: device_id.to_owned(),
            digest: digest(token),
            program,
            csrf,
            discovery,
            context,
        })
    }
}
