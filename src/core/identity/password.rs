//! Fixed, bounded Argon2id v19 parameters. Password bytes are never logged.
use argon2::{Algorithm, Argon2, Params, Version};
use std::io::Read;

pub(super) fn derive(password: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    let params = Params::new(19 * 1024, 2, 1, Some(32)).map_err(|_| "password_parameters")?;
    let mut output = [0; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut output)
        .map_err(|_| "password_hash_unavailable")?;
    Ok(output)
}
pub(crate) fn read(stdin: bool) -> Result<String, String> {
    let password = if stdin {
        let mut bytes = Vec::new();
        std::io::stdin()
            .take(1027)
            .read_to_end(&mut bytes)
            .map_err(|_| "password_input_unavailable")?;
        let text = String::from_utf8(bytes).map_err(|_| "invalid_password_input")?;
        let line = text.strip_suffix('\n').unwrap_or(&text);
        line.strip_suffix('\r').unwrap_or(line).to_owned()
    } else {
        rpassword::prompt_password("Password: ").map_err(|_| "password_input_unavailable")?
    };
    if password.len() < 12 || password.len() > 1024 || password.contains(['\0', '\r', '\n']) {
        return Err("password_must_be_12_to_1024_utf8_bytes_without_line_breaks".into());
    }
    Ok(password)
}
pub(crate) fn valid_username(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.trim() == value
        && !value.chars().any(char::is_control)
}
pub(super) fn random() -> Result<String, String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| "secure_random_unavailable")?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
pub(super) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
