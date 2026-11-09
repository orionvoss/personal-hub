use std::io::Read;

const PREFIX: &str = "phubk1_";
const LENGTH: usize = PREFIX.len() + 64;

pub(super) fn generate() -> Result<String, String> {
    Ok(format!("{PREFIX}{}", random()?))
}

pub(super) fn valid(key: &str) -> bool {
    key.strip_prefix(PREFIX).is_some_and(|secret| {
        secret.len() == 64
            && secret
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

pub(crate) fn read(stdin: bool) -> Result<String, String> {
    let key = if stdin {
        let mut text = String::new();
        let limit = (LENGTH + 3) as u64; // A complete key, optional CRLF, and an overflow byte.
        let read = std::io::stdin()
            .take(limit)
            .read_to_string(&mut text)
            .map_err(|_| "access_key_input_unavailable")?;
        if read as u64 == limit {
            return Err("invalid_access_key_input".into());
        }
        text
    } else {
        rpassword::prompt_password("Access key: ").map_err(|_| "access_key_input_unavailable")?
    };
    let key = key.strip_suffix('\n').unwrap_or(&key);
    let key = key.strip_suffix('\r').unwrap_or(key);
    if !valid(key) {
        return Err("invalid_access_key_input".into());
    }
    Ok(key.to_owned())
}

pub(super) fn random() -> Result<String, String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| "secure_random_unavailable")?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
