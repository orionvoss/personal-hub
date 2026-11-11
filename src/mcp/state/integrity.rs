//! Hash the existing JSON representation without copying the journal or its bytes.
use super::State;
use sha2::{Digest, Sha256};
use std::io::{self, BufWriter, Write};

struct HashWriter(Sha256);

impl Write for HashWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl State {
    pub(super) fn digest(&mut self) -> Result<String, String> {
        // Preserve field order and the empty integrity field used by format 1.
        // Buffer JSON's small tokens before hashing, with bounded extra memory.
        let mut writer = BufWriter::with_capacity(64 * 1024, HashWriter(Sha256::new()));
        let previous = std::mem::take(&mut self.integrity);
        let result = serde_json::to_writer(&mut writer, &*self);
        self.integrity = previous;
        result.map_err(|_| "invalid_adapter_state")?;
        let hash = writer
            .into_inner()
            .map_err(|_| "invalid_adapter_state")?
            .0
            .finalize();
        Ok(hash.iter().map(|b| format!("{b:02x}")).collect())
    }
}
