use openssl::{
    base64::{decode_block, encode_block},
    hash::MessageDigest,
    pkcs5::pbkdf2_hmac,
    rand::rand_bytes,
    symm::{Cipher, decrypt_aead, encrypt_aead},
};
use serde_json::{Value, json};

const VAULT_ID: &str = "fixture-vault";
const KEY_ID: &str = "fixture-data-key";

pub(super) fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    rand_bytes(&mut bytes).unwrap();
    bytes
}

fn seal(key: &[u8], iv: &[u8], aad: &Value, plaintext: &[u8]) -> String {
    let mut tag = [0; 16];
    let mut ciphertext = encrypt_aead(
        Cipher::aes_256_gcm(),
        key,
        Some(iv),
        aad.to_string().as_bytes(),
        plaintext,
        &mut tag,
    )
    .unwrap();
    ciphertext.extend(tag);
    encode_block(&ciphertext)
}

fn unseal(key: &[u8], data: &Value, aad: &Value) -> Result<Vec<u8>, openssl::error::ErrorStack> {
    let bytes = decode_block(data["ciphertext"].as_str().unwrap()).unwrap();
    let iv = decode_block(data["iv"].as_str().unwrap()).unwrap();
    let (ciphertext, tag) = bytes.split_at(bytes.len() - 16);
    decrypt_aead(
        Cipher::aes_256_gcm(),
        key,
        Some(&iv),
        aad.to_string().as_bytes(),
        ciphertext,
        tag,
    )
}

pub(super) fn header_data(password: &str, key: &[u8]) -> Value {
    let salt = random_bytes::<16>();
    let iv = random_bytes::<12>();
    let mut kek = [0; 32];
    pbkdf2_hmac(
        password.as_bytes(),
        &salt,
        600_000,
        MessageDigest::sha256(),
        &mut kek,
    )
    .unwrap();
    let salt = encode_block(&salt);
    let aad = json!([
        "personal-hub-vault-wrap",
        1,
        VAULT_ID,
        KEY_ID,
        "PBKDF2",
        "SHA-256",
        600000,
        salt
    ]);
    json!({"format":1,"vault_id":VAULT_ID,"key_id":KEY_ID,
        "kdf":{"name":"PBKDF2","hash":"SHA-256","iterations":600000,"salt":salt},
        "wrap":{"iv":encode_block(&iv),"ciphertext":seal(&kek,&iv,&aad,key)}})
}

pub(super) fn unlock_header(
    data: &Value,
    password: &str,
) -> Result<Vec<u8>, openssl::error::ErrorStack> {
    let salt = decode_block(data["kdf"]["salt"].as_str().unwrap()).unwrap();
    let mut kek = [0; 32];
    pbkdf2_hmac(
        password.as_bytes(),
        &salt,
        600_000,
        MessageDigest::sha256(),
        &mut kek,
    )
    .unwrap();
    let aad = json!([
        "personal-hub-vault-wrap",
        1,
        data["vault_id"],
        data["key_id"],
        "PBKDF2",
        "SHA-256",
        600000,
        data["kdf"]["salt"]
    ]);
    unseal(&kek, &data["wrap"], &aad)
}

pub(super) fn item_data(key: &[u8], id: &str, revision: &str, plaintext: &Value) -> Value {
    let iv = random_bytes::<12>();
    let aad = json!(["personal-hub-vault-item", 1, VAULT_ID, KEY_ID, id, revision]);
    json!({"format":1,"vault_id":VAULT_ID,"key_id":KEY_ID,"revision_id":revision,
        "iv":encode_block(&iv),"ciphertext":seal(key,&iv,&aad,plaintext.to_string().as_bytes())})
}

pub(super) fn open_item(key: &[u8], id: &str, data: &Value) -> Value {
    let aad = json!([
        "personal-hub-vault-item",
        1,
        data["vault_id"],
        data["key_id"],
        id,
        data["revision_id"]
    ]);
    serde_json::from_slice(&unseal(key, data, &aad).unwrap()).unwrap()
}
