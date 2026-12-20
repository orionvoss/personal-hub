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
    Unavailable(String),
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
    let file = options
        .open(path)
        .map_err(|error| SecretError::Unavailable(error.to_string()))?;
    read_verified_key_file(file)
}

fn read_verified_key_file(mut file: std::fs::File) -> Result<Zeroizing<[u8; 32]>, SecretError> {
    let metadata = file
        .metadata()
        .map_err(|error| SecretError::Unavailable(error.to_string()))?;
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
        .map_err(|error| SecretError::Unavailable(error.to_string()))?;
    Ok(key)
}

#[cfg(unix)]
pub(crate) fn load_or_create_private_key_file(
    path: &Path,
    tmp_prefix: &str,
) -> Result<Zeroizing<[u8; 32]>, SecretError> {
    use std::os::unix::fs::OpenOptionsExt;
    match OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::CLOEXEC).bits() as i32)
        .open(path)
    {
        Ok(file) => read_verified_key_file(file),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            create_private_key_file(path, tmp_prefix)
        }
        Err(error) => Err(SecretError::Unavailable(error.to_string())),
    }
}

#[cfg(unix)]
pub(crate) fn create_private_key_file(
    path: &Path,
    tmp_prefix: &str,
) -> Result<Zeroizing<[u8; 32]>, SecretError> {
    use std::{
        fs,
        io::Write,
        os::unix::fs::{OpenOptionsExt, PermissionsExt},
    };
    let parent = path
        .parent()
        .ok_or_else(|| SecretError::Unavailable("key path missing parent".to_owned()))?;
    fs::create_dir_all(parent)
        .map_err(|error| SecretError::Unavailable(format!("cannot create key dir: {error}")))?;
    let mut key = Zeroizing::new([0u8; 32]);
    getrandom::fill(key.as_mut()).map_err(|_| SecretError::RandomUnavailable)?;
    let suffix = probe_core::random_hex(6).map_err(|_| SecretError::RandomUnavailable)?;
    let tmp = parent.join(format!("{tmp_prefix}{suffix}"));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::CLOEXEC).bits() as i32)
        .open(&tmp)
        .map_err(|error| SecretError::Unavailable(format!("cannot create key temp: {error}")))?;
    file.write_all(key.as_ref())
        .and_then(|()| file.sync_all())
        .map_err(|error| {
            let _ = fs::remove_file(&tmp);
            SecretError::Unavailable(format!("cannot write key temp: {error}"))
        })?;
    drop(file);
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).map_err(|error| {
        let _ = fs::remove_file(&tmp);
        SecretError::Unavailable(format!("cannot set key temp permissions: {error}"))
    })?;
    match fs::hard_link(&tmp, path) {
        Ok(()) => {
            let _ = fs::remove_file(&tmp);
            Ok(key)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = fs::remove_file(&tmp);
            read_private_key_file(path)
        }
        Err(error) => {
            let _ = fs::remove_file(&tmp);
            Err(SecretError::Unavailable(format!(
                "cannot publish key atomically: {error}"
            )))
        }
    }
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
