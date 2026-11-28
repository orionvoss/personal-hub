//! Separate installation key; never exposed through mail API or Debug.
use super::{
    config::Config,
    providers::{ProviderError, Result},
};
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs::OpenOptions, io::Read};
use zeroize::Zeroizing;
pub(crate) struct Secrets {
    cipher: Aes256Gcm,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    format: u8,
    iv: String,
    ciphertext: String,
}
impl Secrets {
    pub(crate) fn load(config: &Config) -> Result<Self> {
        let path = config
            .key_file
            .as_ref()
            .ok_or_else(|| ProviderError::new("mail_key_not_configured"))?;
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
        }
        let mut file = options
            .open(path)
            .map_err(|_| ProviderError::new("mail_key_unavailable"))?;
        let metadata = file
            .metadata()
            .map_err(|_| ProviderError::new("mail_key_unavailable"))?;
        if !metadata.is_file() || metadata.len() != 32 {
            return Err(ProviderError::new("mail_invalid_key_file"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if metadata.mode() & 0o077 != 0 || metadata.uid() != rustix::process::geteuid().as_raw()
            {
                return Err(ProviderError::new("mail_private_key_required"));
            }
        }
        #[cfg(not(unix))]
        {
            return Err(ProviderError::new("mail_linux_key_required"));
        }
        let mut key = Zeroizing::new([0; 32]);
        file.read_exact(key.as_mut())
            .map_err(|_| ProviderError::new("mail_key_unavailable"))?;
        let cipher = Aes256Gcm::new_from_slice(key.as_ref())
            .map_err(|_| ProviderError::new("mail_invalid_key_file"))?;
        Ok(Self { cipher })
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
        if plaintext.len() > 64 * 1024 {
            return Err(ProviderError::new("mail_secret_too_large"));
        }
        let aad = Self::aad(account, provider)?;
        let mut iv = [0; 12];
        getrandom::fill(&mut iv).map_err(|_| ProviderError::new("mail_random_unavailable"))?;
        let ciphertext = self
            .cipher
            .encrypt(
                Nonce::from_slice(&iv),
                Payload {
                    msg: &plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| ProviderError::new("mail_secret_encryption"))?;
        serde_json::to_string(&Envelope {
            format: 1,
            iv: STANDARD.encode(iv),
            ciphertext: STANDARD.encode(ciphertext),
        })
        .map_err(|_| ProviderError::new("mail_secret_encoding"))
    }
    pub(crate) fn open(&self, account: &str, provider: &str, encoded: &str) -> Result<Value> {
        if encoded.len() > 90 * 1024 {
            return Err(ProviderError::new("mail_invalid_secret"));
        }
        let value: Envelope =
            serde_json::from_str(encoded).map_err(|_| ProviderError::new("mail_invalid_secret"))?;
        let iv = STANDARD
            .decode(&value.iv)
            .map_err(|_| ProviderError::new("mail_invalid_secret"))?;
        let ciphertext = STANDARD
            .decode(&value.ciphertext)
            .map_err(|_| ProviderError::new("mail_invalid_secret"))?;
        if value.format != 1
            || iv.len() != 12
            || !(16..=65_552).contains(&ciphertext.len())
            || STANDARD.encode(&iv) != value.iv
            || STANDARD.encode(&ciphertext) != value.ciphertext
        {
            return Err(ProviderError::new("mail_invalid_secret"));
        }
        let aad = Self::aad(account, provider)?;
        let plaintext = Zeroizing::new(
            self.cipher
                .decrypt(
                    Nonce::from_slice(&iv),
                    Payload {
                        msg: &ciphertext,
                        aad: &aad,
                    },
                )
                .map_err(|_| ProviderError::new("mail_secret_key_mismatch"))?,
        );
        serde_json::from_slice(&plaintext).map_err(|_| ProviderError::new("mail_invalid_secret"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credentials_are_bound_to_account_provider_and_key() {
        let secrets = Secrets {
            cipher: Aes256Gcm::new_from_slice(&[7; 32]).unwrap(),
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
            cipher: Aes256Gcm::new_from_slice(&[8; 32]).unwrap(),
        };
        assert!(other.open("mail-test-account", "graph", &sealed).is_err());
        let mut envelope: Envelope = serde_json::from_str(&sealed).unwrap();
        let mut bytes = STANDARD.decode(&envelope.ciphertext).unwrap();
        bytes[0] ^= 1;
        envelope.ciphertext = STANDARD.encode(bytes);
        assert!(
            secrets
                .open(
                    "mail-test-account",
                    "graph",
                    &serde_json::to_string(&envelope).unwrap()
                )
                .is_err()
        );
    }
}
