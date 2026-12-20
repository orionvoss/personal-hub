//! Isolated AES-256-GCM sealing for third-party IP quality API keys.
//! Keys live in a dedicated 0600 file and are never sent to remote agents or echoed in full.

use crate::core::secrets::{SealedBox, SecretError, load_or_create_private_key_file};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const MAX_PLAINTEXT_BYTES: usize = 2048;
const MAX_CIPHERTEXT_BYTES: usize = MAX_PLAINTEXT_BYTES + 16;
const MAX_ENCODED_BYTES: usize = 4096;

pub(crate) struct ProbeSecrets {
    sealed_box: SealedBox,
}

impl ProbeSecrets {
    pub(crate) fn load_or_create(path: &Path) -> Result<Self, String> {
        let key =
            load_or_create_private_key_file(path, ".probe-key.tmp.").map_err(
                |error| match error {
                    SecretError::Unavailable(msg) => {
                        format!("cannot load probe key file {}: {msg}", path.display())
                    }
                    SecretError::InvalidKeyFile => {
                        "probe key file must be a 32-byte regular file".to_owned()
                    }
                    SecretError::PrivateKeyRequired => {
                        "probe key file must be owned by service user with mode 0600".to_owned()
                    }
                    SecretError::RandomUnavailable => "random generator unavailable".to_owned(),
                    _ => "invalid probe key".to_owned(),
                },
            )?;
        let sealed_box =
            SealedBox::from_key_bytes(key.as_ref()).map_err(|_| "invalid probe key".to_owned())?;
        Ok(Self { sealed_box })
    }

    #[cfg(test)]
    pub(crate) fn from_test_bytes(bytes: [u8; 32]) -> Self {
        Self {
            sealed_box: SealedBox::from_key_bytes(&bytes).unwrap(),
        }
    }

    fn aad(provider: &str) -> Result<Vec<u8>, String> {
        serde_json::to_vec(&serde_json::json!([
            "personal-hub-probe-api-key",
            1,
            provider
        ]))
        .map_err(|_| "cannot encode probe key AAD".to_owned())
    }

    pub(crate) fn seal(&self, provider: &str, secret: &str) -> Result<String, String> {
        if secret.is_empty() || secret.len() > MAX_PLAINTEXT_BYTES {
            return Err("invalid_api_key_length".to_owned());
        }
        let aad = Self::aad(provider)?;
        self.sealed_box
            .seal_bytes(secret.as_bytes(), &aad, MAX_PLAINTEXT_BYTES)
            .map_err(|error| match error {
                SecretError::TooLarge => "invalid_api_key_length".to_owned(),
                SecretError::RandomUnavailable => "random generator unavailable".to_owned(),
                SecretError::EncryptionFailed => "probe secret encryption failed".to_owned(),
                _ => "probe secret encode failed".to_owned(),
            })
    }

    pub(crate) fn open(&self, provider: &str, encoded: &str) -> Result<Zeroizing<String>, String> {
        let aad = Self::aad(provider)?;
        let plaintext = self
            .sealed_box
            .open_bytes(encoded, &aad, MAX_ENCODED_BYTES, MAX_CIPHERTEXT_BYTES)
            .map_err(|error| match error {
                SecretError::KeyMismatch => "probe secret key mismatch".to_owned(),
                _ => "invalid probe secret envelope".to_owned(),
            })?;
        let text = String::from_utf8(plaintext.to_vec())
            .map_err(|_| "invalid UTF-8 in probe secret".to_owned())?;
        Ok(Zeroizing::new(text))
    }
}

pub(crate) fn default_key_path(probe_db_path: &Path) -> PathBuf {
    probe_db_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(".probe.key")
}

pub(crate) fn mask_key_hint(secret: &str) -> String {
    let trimmed = secret.trim();
    if trimmed.chars().count() <= 6 {
        return "••••••".to_owned();
    }
    let start = trimmed
        .char_indices()
        .rev()
        .nth(3)
        .map(|(index, _)| index)
        .unwrap_or(0);
    format!("••••{}", &trimmed[start..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_key_sealing_is_bound_to_provider_and_masks_output() {
        let s = ProbeSecrets::from_test_bytes([42u8; 32]);
        let sealed = s.seal("abuseipdb", "sk-test-secret-1234").unwrap();
        assert!(!sealed.contains("sk-test-secret"));
        assert_eq!(
            s.open("abuseipdb", &sealed).unwrap().as_str(),
            "sk-test-secret-1234"
        );
        assert!(s.open("ipregistry", &sealed).is_err());
        assert_eq!(mask_key_hint("sk-test-secret-1234"), "••••1234");
        assert_eq!(mask_key_hint("abc"), "••••••");
        assert_eq!(mask_key_hint("密钥一二三四五六七"), "••••四五六七");
        assert_eq!(mask_key_hint("🔑密钥一二三"), "••••••");
        assert_eq!(mask_key_hint("🔑🔑密钥一二三四"), "••••一二三四");
    }
}
