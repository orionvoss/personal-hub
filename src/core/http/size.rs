//! Count the actual JSON wire representation without allocating another body.
use super::ApiError;
use serde::Serialize;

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
