//! Shared private key file handling and canonical AES-256-GCM envelopes.

use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{fs::OpenOptions, io::Read, path::Path};
use zeroize::Zeroizing;

#[derive(Debug)]
pub(crate) enum SecretError {
    Unavailable,
    InvalidKeyFile,
    PrivateKeyRequired,
    #[cfg_attr(unix, allow(dead_code))]
    UnsupportedPlatform,
    RandomUnavailable,
    EncryptionFailed,
    EncodingFailed,
    TooLarge,
    InvalidEnvelope,
    KeyMismatch,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    format: u8,
    iv: String,
    ciphertext: String,
}

pub(crate) struct SealedBox {
    cipher: Aes256Gcm,
}

impl SealedBox {
    pub(crate) fn from_key_bytes(key: &[u8]) -> Result<Self, SecretError> {
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| SecretError::InvalidKeyFile)?;
        Ok(Self { cipher })
    }

    pub(crate) fn seal_bytes(
        &self,
        plaintext: &[u8],
        aad: &[u8],
        max_plaintext: usize,
    ) -> Result<String, SecretError> {
        if plaintext.len() > max_plaintext {
            return Err(SecretError::TooLarge);
        }
        let mut iv = [0u8; 12];
        getrandom::fill(&mut iv).map_err(|_| SecretError::RandomUnavailable)?;
        let ciphertext = self
            .cipher
            .encrypt(
                Nonce::from_slice(&iv),
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| SecretError::EncryptionFailed)?;
        serde_json::to_string(&Envelope {
            format: 1,
            iv: STANDARD.encode(iv),
            ciphertext: STANDARD.encode(ciphertext),
        })
        .map_err(|_| SecretError::EncodingFailed)
    }

    pub(crate) fn open_bytes(
        &self,
        encoded: &str,
        aad: &[u8],
        max_encoded: usize,
        max_ciphertext: usize,
    ) -> Result<Zeroizing<Vec<u8>>, SecretError> {
        if encoded.len() > max_encoded {
            return Err(SecretError::InvalidEnvelope);
        }
        let value: Envelope =
            serde_json::from_str(encoded).map_err(|_| SecretError::InvalidEnvelope)?;
        let iv = STANDARD
            .decode(&value.iv)
            .map_err(|_| SecretError::InvalidEnvelope)?;
        let ciphertext = STANDARD
            .decode(&value.ciphertext)
            .map_err(|_| SecretError::InvalidEnvelope)?;
        if value.format != 1
            || iv.len() != 12
            || !(16..=max_ciphertext).contains(&ciphertext.len())
            || STANDARD.encode(&iv) != value.iv
            || STANDARD.encode(&ciphertext) != value.ciphertext
        {
            return Err(SecretError::InvalidEnvelope);
        }
        let plaintext = Zeroizing::new(
            self.cipher
                .decrypt(
                    Nonce::from_slice(&iv),
                    Payload {
                        msg: &ciphertext,
                        aad,
                    },
                )
                .map_err(|_| SecretError::KeyMismatch)?,
        );
        Ok(plaintext)
    }
}

pub(crate) fn read_private_key_file(path: &Path) -> Result<Zeroizing<[u8; 32]>, SecretError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(
            (rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::CLOEXEC).bits() as i32,
        );
    }
    let file = options.open(path).map_err(|_| SecretError::Unavailable)?;
    read_verified_key_file(file)
}

fn read_verified_key_file(mut file: std::fs::File) -> Result<Zeroizing<[u8; 32]>, SecretError> {
    let metadata = file.metadata().map_err(|_| SecretError::Unavailable)?;
    if !metadata.is_file() || metadata.len() != 32 {
        return Err(SecretError::InvalidKeyFile);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.mode() & 0o077 != 0 || metadata.uid() != rustix::process::geteuid().as_raw() {
            return Err(SecretError::PrivateKeyRequired);
        }
    }
    #[cfg(not(unix))]
    {
        return Err(SecretError::UnsupportedPlatform);
    }
    let mut key = Zeroizing::new([0u8; 32]);
    file.read_exact(key.as_mut())
        .map_err(|_| SecretError::Unavailable)?;
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_box_rejects_non_canonical_base64_and_oversized_payloads() {
        let s = SealedBox::from_key_bytes(&[9u8; 32]).unwrap();
        let sealed = s.seal_bytes(b"hello", b"aad-1", 64).unwrap();
        assert_eq!(
            s.open_bytes(&sealed, b"aad-1", 512, 80).unwrap().as_slice(),
            b"hello"
        );
        assert!(matches!(
            s.open_bytes(&sealed, b"aad-2", 512, 80),
            Err(SecretError::KeyMismatch)
        ));
        assert!(matches!(
            s.open_bytes(&sealed, b"aad-1", 10, 80),
            Err(SecretError::InvalidEnvelope)
        ));
        let mut parsed: serde_json::Value = serde_json::from_str(&sealed).unwrap();
        let iv = parsed["iv"].as_str().unwrap().to_owned();
        parsed["iv"] = serde_json::Value::String(format!("{iv}="));
        assert!(matches!(
            s.open_bytes(&parsed.to_string(), b"aad-1", 512, 80),
            Err(SecretError::InvalidEnvelope)
        ));
    }
}
