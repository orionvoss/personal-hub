//! Isolated AES-256-GCM sealing for third-party IP quality API keys.
//! Keys live in a dedicated 0600 file and are never sent to remote agents or echoed in full.

use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    format: u8,
    iv: String,
    ciphertext: String,
}

pub(crate) struct ProbeSecrets {
    cipher: Aes256Gcm,
}

impl ProbeSecrets {
    pub(crate) fn load_or_create(path: &Path) -> Result<Self, String> {
        let key = if path.exists() {
            read_key(path)?
        } else {
            create_key(path)?
        };
        let cipher =
            Aes256Gcm::new_from_slice(key.as_ref()).map_err(|_| "invalid probe key".to_owned())?;
        Ok(Self { cipher })
    }

    #[cfg(test)]
    pub(crate) fn from_test_bytes(bytes: [u8; 32]) -> Self {
        Self {
            cipher: Aes256Gcm::new_from_slice(&bytes).unwrap(),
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
        let plaintext = Zeroizing::new(secret.as_bytes().to_vec());
        if plaintext.is_empty() || plaintext.len() > 2048 {
            return Err("invalid_api_key_length".to_owned());
        }
        let aad = Self::aad(provider)?;
        let mut iv = [0u8; 12];
        getrandom::fill(&mut iv).map_err(|_| "random generator unavailable".to_owned())?;
        let ciphertext = self
            .cipher
            .encrypt(
                Nonce::from_slice(&iv),
                Payload {
                    msg: &plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| "probe secret encryption failed".to_owned())?;
        serde_json::to_string(&Envelope {
            format: 1,
            iv: STANDARD.encode(iv),
            ciphertext: STANDARD.encode(ciphertext),
        })
        .map_err(|_| "probe secret encode failed".to_owned())
    }

    pub(crate) fn open(&self, provider: &str, encoded: &str) -> Result<Zeroizing<String>, String> {
        let env: Envelope = serde_json::from_str(encoded)
            .map_err(|_| "invalid probe secret envelope".to_owned())?;
        if env.format != 1 {
            return Err("unsupported probe secret format".to_owned());
        }
        let iv = STANDARD
            .decode(&env.iv)
            .map_err(|_| "invalid probe secret iv".to_owned())?;
        let ciphertext = STANDARD
            .decode(&env.ciphertext)
            .map_err(|_| "invalid probe secret ciphertext".to_owned())?;
        if iv.len() != 12 {
            return Err("invalid probe secret iv length".to_owned());
        }
        let aad = Self::aad(provider)?;
        let plaintext = Zeroizing::new(
            self.cipher
                .decrypt(
                    Nonce::from_slice(&iv),
                    Payload {
                        msg: &ciphertext,
                        aad: &aad,
                    },
                )
                .map_err(|_| "probe secret key mismatch".to_owned())?,
        );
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
    if trimmed.len() <= 6 {
        return "••••••".to_owned();
    }
    let suffix = &trimmed[trimmed.len().saturating_sub(4)..];
    format!("••••{suffix}")
}

fn read_key(path: &Path) -> Result<Zeroizing<[u8; 32]>, String> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(path)
        .map_err(|e| format!("cannot open probe key file {}: {e}", path.display()))?;
    let meta = file
        .metadata()
        .map_err(|_| "cannot stat probe key file".to_owned())?;
    if !meta.is_file() || meta.len() != 32 {
        return Err("probe key file must be a 32-byte regular file".to_owned());
    }
    if meta.mode() & 0o077 != 0 || meta.uid() != rustix::process::geteuid().as_raw() {
        return Err("probe key file must be owned by service user with mode 0600".to_owned());
    }
    let mut key = Zeroizing::new([0u8; 32]);
    file.read_exact(key.as_mut())
        .map_err(|_| "cannot read probe key file".to_owned())?;
    Ok(key)
}

fn create_key(path: &Path) -> Result<Zeroizing<[u8; 32]>, String> {
    let parent = path
        .parent()
        .ok_or_else(|| "probe key path missing parent".to_owned())?;
    fs::create_dir_all(parent).map_err(|e| format!("cannot create probe key dir: {e}"))?;
    let mut key = Zeroizing::new([0u8; 32]);
    getrandom::fill(key.as_mut()).map_err(|_| "random generator unavailable".to_owned())?;
    let tmp = parent.join(format!(".probe-key.tmp.{}", probe_core::random_hex(6)?));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(&tmp)
        .map_err(|e| format!("cannot create probe key temp: {e}"))?;
    file.write_all(key.as_ref())
        .and_then(|()| file.sync_all())
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("cannot write probe key temp: {e}")
        })?;
    drop(file);
    let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    match fs::hard_link(&tmp, path) {
        Ok(()) => {
            let _ = fs::remove_file(&tmp);
            Ok(key)
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = fs::remove_file(&tmp);
            read_key(path)
        }
        Err(err) => {
            let _ = fs::remove_file(&tmp);
            Err(format!("cannot publish probe key atomically: {err}"))
        }
    }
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
    }
}
