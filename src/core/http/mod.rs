//! Shared replies, wire size accounting, and sanitized errors; app owns route composition.
mod assets;
pub(crate) use assets::{
    ASSETS as SHARED_ASSETS, StaticAsset, asset_routes, cached_asset, etag_for, page_asset,
};

use axum::{
    Json,
    http::{
        StatusCode,
        header::{CACHE_CONTROL, WWW_AUTHENTICATE},
    },
    response::{IntoResponse, Response},
};
use serde::Serialize;
use serde_json::{Value, json};

pub(crate) struct Reply {
    pub(crate) status: StatusCode,
    pub(crate) body: Value,
}

impl Reply {
    pub(crate) fn ok(body: Value) -> Self {
        Self {
            status: StatusCode::OK,
            body,
        }
    }
    pub(crate) fn conflict(body: Value) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            body,
        }
    }
    pub(crate) fn from_cached(status: u16, body: &str) -> Result<Self, ApiError> {
        let status = match status {
            200 => StatusCode::OK,
            409 => StatusCode::CONFLICT,
            _ => return Err(ApiError::internal()),
        };
        Ok(Self {
            status,
            body: serde_json::from_str(body).map_err(|_| ApiError::internal())?,
        })
    }
}

impl IntoResponse for Reply {
    fn into_response(self) -> Response {
        (self.status, [(CACHE_CONTROL, "no-store")], Json(self.body)).into_response()
    }
}

// Errors never include input, headers, SQL parameters or underlying library messages.
pub(crate) struct ApiError {
    status: StatusCode,
    pub(crate) code: &'static str,
    plain_not_found: bool,
}

impl ApiError {
    pub(crate) fn unauthorized() -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            code: "unauthorized",
            plain_not_found: false,
        }
    }
    pub(crate) fn entry_denied() -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "not_found",
            plain_not_found: true,
        }
    }
    pub(crate) fn bad_request(code: &'static str) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code,
            plain_not_found: false,
        }
    }
    pub(crate) fn payload_too_large() -> Self {
        Self {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            code: "payload_too_large",
            plain_not_found: false,
        }
    }
    pub(crate) fn conflict(code: &'static str) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            code,
            plain_not_found: false,
        }
    }
    pub(crate) fn not_found(code: &'static str) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code,
            plain_not_found: false,
        }
    }
    pub(crate) fn internal() -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal_error",
            plain_not_found: false,
        }
    }
    pub(crate) fn service_unavailable(code: &'static str) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code,
            plain_not_found: false,
        }
    }
    pub(crate) fn limited() -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            code: "login_rate_limited",
            plain_not_found: false,
        }
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(error: rusqlite::Error) -> Self {
        tracing::error!(component="database", sqlite_code=?error.sqlite_error_code(), "query failed");
        Self::internal()
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if self.plain_not_found {
            return (
                StatusCode::NOT_FOUND,
                [("cache-control", "no-store"), ("x-entry-state", "denied")],
                "Not Found",
            )
                .into_response();
        }
        let unauthorized = self.status == StatusCode::UNAUTHORIZED;
        let mut response = Reply {
            status: self.status,
            body: json!({"error": self.code}),
        }
        .into_response();
        if unauthorized {
            response
                .headers_mut()
                .insert(WWW_AUTHENTICATE, "Bearer".parse().expect("static header"));
        }
        response
    }
}

#[derive(Default)]
struct JsonSize(usize);

impl std::io::Write for JsonSize {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(crate) fn json_bytes(value: &(impl Serialize + ?Sized)) -> Result<usize, ApiError> {
    let mut size = JsonSize::default();
    serde_json::to_writer(&mut size, value).map_err(|_| ApiError::internal())?;
    Ok(size.0)
}

pub(crate) fn validate_query(raw: Option<&str>) -> Result<(), &'static str> {
    let raw = raw.unwrap_or("");
    if raw.len() > 2048 {
        return Err("invalid_query");
    }
    let mut decoded = Vec::with_capacity(raw.len());
    let mut bytes = raw.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = bytes
                .next()
                .and_then(|b| (b as char).to_digit(16))
                .ok_or("invalid_query")?;
            let low = bytes
                .next()
                .and_then(|b| (b as char).to_digit(16))
                .ok_or("invalid_query")?;
            decoded.push((high * 16 + low) as u8);
        } else {
            decoded.push(byte);
        }
    }
    std::str::from_utf8(&decoded).map_err(|_| "invalid_query")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_query;

    #[test]
    fn raw_query_rejects_invalid_percent_utf8_and_unbounded_input() {
        for raw in ["q=%", "q=%2", "q=%GG", "q=%FF", "q=%C3%28"] {
            assert!(validate_query(Some(raw)).is_err());
        }
        assert!(validate_query(Some("q=%E4%B8%AD%E6%96%87+ABC")).is_ok());
        assert!(validate_query(Some(&"a".repeat(2049))).is_err());
    }
}
