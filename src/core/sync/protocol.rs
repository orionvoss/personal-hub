use crate::core::{http::ApiError, identity::Device};

const PROTOCOL_HEADER: &str = "x-personal-hub-sync-protocol";
pub(crate) const PROTOCOL: u8 = 11;

const GENERATION_HEADER: &str = "x-personal-hub-generation";

pub(crate) fn valid_generation(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

// This runs after authentication and before body/cursor parsing or cache lookup.
pub(crate) fn check_generation(
    headers: &axum::http::HeaderMap,
    device: &Device,
) -> Result<(), ApiError> {
    let mut values = headers.get_all(GENERATION_HEADER).iter();
    let value = values
        .next()
        .ok_or_else(|| ApiError::bad_request("sync_generation_required"))?;
    let value = value
        .to_str()
        .map_err(|_| ApiError::bad_request("invalid_sync_generation"))?;
    if values.next().is_some() || !valid_generation(value) {
        return Err(ApiError::bad_request("invalid_sync_generation"));
    }
    if value != device.sync_generation {
        return Err(ApiError::conflict("sync_generation_mismatch"));
    }
    let mut protocol = headers.get_all(PROTOCOL_HEADER).iter();
    if protocol.next().and_then(|value| value.to_str().ok()) != Some(PROTOCOL.to_string().as_str())
        || protocol.next().is_some()
    {
        return Err(ApiError::conflict("sync_protocol_upgrade_required"));
    }
    Ok(())
}
