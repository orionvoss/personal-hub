//! Real remote adapters; credentials and raw remote errors never implement Debug.
pub(crate) mod cloud;
pub(crate) mod gmail;
pub(crate) mod graph;
pub(crate) mod hosted;
mod http;
pub(crate) mod mime;
mod model;

pub(crate) use model::*;
use serde_json::Value;
pub(crate) const MAX_BODY_BYTES: usize = 64 * 1024;
pub(crate) const MAX_UPLOAD_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const MAX_ATTACHMENTS: usize = 10;
pub(crate) const MAX_JSON_BYTES: usize = 8 * 1024 * 1024;
// Ten supported 2 MiB attachments expand to about 27.4 MiB in MIME. Keep the
// received/sent-copy ceiling consistent with our 32 MiB immutable BLOB limit.
pub(crate) const MAX_MIME_BYTES: usize = 32 * 1024 * 1024;
pub(crate) const MAX_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;
pub(crate) const MAX_MESSAGE_BYTES: usize = 50 * 1024 * 1024;
pub(crate) const MAX_BATCH_BYTES: usize = 128 * 1024 * 1024;
pub(crate) const MAX_MESSAGES: usize = 2000;
pub(crate) const MAX_PAGES: usize = 200;
pub(crate) const MAX_FOLDERS: usize = 200;
pub(crate) const MAX_REMOTE_ATTACHMENTS: usize = 100;
#[derive(Clone, Copy, Debug)]
pub(crate) struct ProviderError {
    pub(crate) code: &'static str,
    pub(crate) uncertain: bool,
}
impl ProviderError {
    pub(crate) fn new(code: &'static str) -> Self {
        Self {
            code,
            uncertain: false,
        }
    }
    pub(crate) fn uncertain(mut self) -> Self {
        self.uncertain = true;
        self
    }
}
impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code)
    }
}
impl std::error::Error for ProviderError {}
pub(crate) type Result<T> = std::result::Result<T, ProviderError>;
pub(super) fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or("").to_owned()
}
pub(super) fn remote_id(value: &Value, key: &str) -> Result<String> {
    let id = value[key]
        .as_str()
        .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
    if id.is_empty() || id.len() > 2048 || id.chars().any(char::is_control) {
        return Err(ProviderError::new("mail_invalid_remote_response"));
    }
    Ok(id.to_owned())
}
