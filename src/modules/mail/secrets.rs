//! Separate installation key; never exposed through mail API or Debug.
use super::{
    config::Config,
    providers::{ProviderError, Result},
};
use crate::core::secrets::{SealedBox, SecretError, read_private_key_file};
use serde_json::Value;
use zeroize::Zeroizing;

const MAX_PLAINTEXT_BYTES: usize = 64 * 1024;
const MAX_ENCODED_BYTES: usize = 90 * 1024;
const MAX_CIPHERTEXT_BYTES: usize = 65_552;

pub(crate) struct Secrets {
    sealed_box: SealedBox,
}

impl Secrets {
    pub(crate) fn load(config: &Config) -> Result<Self> {
        let path = config
            .key_file
            .as_ref()
            .ok_or_else(|| ProviderError::new("mail_key_not_configured"))?;
        let key = read_private_key_file(path).map_err(|error| match error {
            SecretError::InvalidKeyFile => ProviderError::new("mail_invalid_key_file"),
            SecretError::PrivateKeyRequired => ProviderError::new("mail_private_key_required"),
            SecretError::UnsupportedPlatform => ProviderError::new("mail_linux_key_required"),
            _ => ProviderError::new("mail_key_unavailable"),
        })?;
        let sealed_box = SealedBox::from_key_bytes(key.as_ref())
            .map_err(|_| ProviderError::new("mail_invalid_key_file"))?;
        Ok(Self { sealed_box })
    }

    fn aad(account: &str, provider: &str) -> Result<Vec<u8>> {
        if !crate::core::identity::valid_id(account)
            || !matches!(provider, "graph" | "gmail" | "hosted")
        {
            return Err(ProviderError::new("mail_invalid_credential_binding"));
        }
        serde_json::to_vec(&serde_json::json!([
            "personal-hub-mail-credentials",
            1,
            account,
            provider
        ]))
        .map_err(|_| ProviderError::new("mail_secret_encoding"))
    }

    pub(crate) fn seal(&self, account: &str, provider: &str, value: &Value) -> Result<String> {
        let plaintext = Zeroizing::new(
            serde_json::to_vec(value).map_err(|_| ProviderError::new("mail_secret_encoding"))?,
        );
        let aad = Self::aad(account, provider)?;
        self.sealed_box
            .seal_bytes(&plaintext, &aad, MAX_PLAINTEXT_BYTES)
            .map_err(|error| match error {
                SecretError::TooLarge => ProviderError::new("mail_secret_too_large"),
                SecretError::RandomUnavailable => ProviderError::new("mail_random_unavailable"),
                SecretError::EncryptionFailed => ProviderError::new("mail_secret_encryption"),
                _ => ProviderError::new("mail_secret_encoding"),
            })
    }

    pub(crate) fn open(&self, account: &str, provider: &str, encoded: &str) -> Result<Value> {
        let aad = Self::aad(account, provider)?;
        let plaintext = self
            .sealed_box
            .open_bytes(encoded, &aad, MAX_ENCODED_BYTES, MAX_CIPHERTEXT_BYTES)
            .map_err(|error| match error {
                SecretError::KeyMismatch => ProviderError::new("mail_secret_key_mismatch"),
                _ => ProviderError::new("mail_invalid_secret"),
            })?;
        serde_json::from_slice(&plaintext).map_err(|_| ProviderError::new("mail_invalid_secret"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};

    #[test]
    fn credentials_are_bound_to_account_provider_and_key() {
        let secrets = Secrets {
            sealed_box: SealedBox::from_key_bytes(&[7; 32]).unwrap(),
        };
        let value = serde_json::json!({"access_token":"isolated-test-token","refresh_token":"isolated-refresh"});
        let sealed = secrets.seal("mail-test-account", "graph", &value).unwrap();
        assert!(!sealed.contains("isolated"));
        assert_eq!(
            secrets.open("mail-test-account", "graph", &sealed).unwrap(),
            value
        );
        assert!(secrets.open("another-account", "graph", &sealed).is_err());
        assert!(
            secrets
                .open("mail-test-account", "cloud_mail", &sealed)
                .is_err()
        );
        let other = Secrets {
            sealed_box: SealedBox::from_key_bytes(&[8; 32]).unwrap(),
        };
        assert!(other.open("mail-test-account", "graph", &sealed).is_err());
        let mut envelope: Value = serde_json::from_str(&sealed).unwrap();
        let mut bytes = STANDARD
            .decode(envelope["ciphertext"].as_str().unwrap())
            .unwrap();
        bytes[0] ^= 1;
        envelope["ciphertext"] = Value::String(STANDARD.encode(bytes));
        assert!(
            secrets
                .open("mail-test-account", "graph", &envelope.to_string())
                .is_err()
        );
    }
}
