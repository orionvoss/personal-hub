//! The owner CLI and clients derive this credential. HTTP login never needs the root key.
use hkdf::Hkdf;
use sha2::Sha256;
use std::fmt::Write;
use zeroize::Zeroizing;

pub(crate) fn auth_key(root: &str) -> String {
    let mut bytes = Zeroizing::new([0_u8; 32]);
    Hkdf::<Sha256>::new(None, root.as_bytes())
        .expand(b"personal-hub/auth/v1", bytes.as_mut())
        .expect("32-byte HKDF-SHA256 output");
    let mut credential = String::from("phuba1_");
    for byte in bytes.iter() {
        write!(credential, "{byte:02x}").expect("append to string");
    }
    credential
}
