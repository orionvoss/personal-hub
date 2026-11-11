//! Check cursor bindings and encrypted credential envelopes without decrypting them.
use super::{ErrorContext, account, bounded, hash};
use crate::{
    core::identity::valid_id,
    modules::mail::{self, Data, Provider, Snapshot},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::Connection;
use std::collections::BTreeMap;
pub(super) fn validate_cursors(
    c: &Connection,
    objects: &BTreeMap<String, Snapshot>,
) -> Result<(), String> {
    #[derive(serde::Deserialize, serde::Serialize)]
    #[serde(deny_unknown_fields)]
    struct Cursor {
        format: u8,
        folder_id: String,
        delta_link: String,
    }
    let mut query = c
        .prepare("SELECT account_id,scope,cursor_json FROM mail_cursors")
        .context("cannot inspect mail cursors")?;
    let mut rows = query.query([]).context("cannot read mail cursors")?;
    while let Some(row) = rows.next().context("cannot read mail cursor")? {
        let id: String = row.get(0).context("invalid mail cursor account")?;
        let scope: String = row.get(1).context("invalid mail cursor scope")?;
        let encoded: String = row.get(2).context("invalid mail cursor encoding")?;
        if account(objects, &id)?.provider != Provider::Graph
            || !bounded(&scope, 4096 + 7)
            || encoded.len() > 32768
        {
            return Err("invalid mail cursor bounds".into());
        }
        let cursor: Cursor = serde_json::from_str(&encoded).context("invalid mail cursor JSON")?;
        if cursor.format!=1||scope!=format!("folder:{}",cursor.folder_id)||!bounded(&cursor.folder_id,4096)||!mail::providers::graph::valid_cursor_shape(&cursor.folder_id,&cursor.delta_link)
            || !objects.values().any(|s|matches!(&s.data,Some(Data::Folder(f)) if f.account_id==id&&f.remote_id==cursor.folder_id)) {return Err("inconsistent mail cursor or folder reference".into());}
    }
    Ok(())
}

fn encrypted_envelope(encoded: &str) -> Result<(), String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Envelope {
        format: u8,
        iv: String,
        ciphertext: String,
    }
    if encoded.len() > 90 * 1024 {
        return Err("mail credential envelope too large".into());
    }
    let envelope: Envelope =
        serde_json::from_str(encoded).context("invalid encrypted mail credential envelope")?;
    let iv = STANDARD
        .decode(&envelope.iv)
        .context("invalid encrypted mail nonce")?;
    let ciphertext = STANDARD
        .decode(&envelope.ciphertext)
        .context("invalid encrypted mail bytes")?;
    if envelope.format != 1
        || iv.len() != 12
        || !(16..=65_552).contains(&ciphertext.len())
        || STANDARD.encode(&iv) != envelope.iv
        || STANDARD.encode(&ciphertext) != envelope.ciphertext
    {
        return Err("invalid encrypted mail credential bounds".into());
    }
    Ok(())
}

pub(super) fn validate_private(
    c: &Connection,
    objects: &BTreeMap<String, Snapshot>,
) -> Result<(), String> {
    let mut query = c
        .prepare("SELECT account_id,revision,encrypted_json FROM mail_credentials")
        .context("cannot inspect mail credentials")?;
    let mut rows = query.query([]).context("cannot read mail credentials")?;
    while let Some(row) = rows.next().context("cannot read mail credential")? {
        let id: String = row.get(0).context("invalid credential account")?;
        let revision: i64 = row.get(1).context("invalid credential revision")?;
        account(objects, &id)?;
        if revision < 1 {
            return Err("invalid mail credential revision".into());
        }
        encrypted_envelope(
            &row.get::<_, String>(2)
                .context("invalid credential encoding")?,
        )?;
    }
    let mut query=c.prepare("SELECT state_hash,account_id,account_version,provider,owner_session_hash,client_id,generation,private_json,expires_at,consumed FROM mail_authorizations").context("cannot inspect mail authorizations")?;
    let mut rows = query.query([]).context("cannot read mail authorizations")?;
    while let Some(row) = rows.next().context("cannot read mail authorization")? {
        let state: String = row.get(0).context("invalid mail authorization state")?;
        let id: String = row.get(1).context("invalid mail authorization account")?;
        let version: i64 = row.get(2).context("invalid mail authorization version")?;
        let provider: String = row.get(3).context("invalid mail authorization provider")?;
        let session: Vec<u8> = row.get(4).context("invalid mail authorization session")?;
        let device: String = row.get(5).context("invalid mail authorization device")?;
        let generation: String = row
            .get(6)
            .context("invalid mail authorization generation")?;
        let encoded: String = row.get(7).context("invalid mail authorization encoding")?;
        let expires: i64 = row.get(8).context("invalid mail authorization expiry")?;
        let consumed: i64 = row.get(9).context("invalid mail authorization state")?;
        if !hash(&state)
            || account(objects, &id)?.provider.as_str() != provider
            || !objects
                .get(&id)
                .is_some_and(|s| version > 0 && version <= s.version)
            || session.len() != 32
            || !valid_id(&device)
            || !hash(&generation)
            || expires <= 0
            || !matches!(consumed, 0 | 1)
        {
            return Err("invalid mail authorization binding".into());
        }
        encrypted_envelope(&encoded)?;
    }
    Ok(())
}
