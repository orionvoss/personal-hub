//! Check cursor bindings and encrypted credential envelopes without decrypting them.
use super::{account, bounded, hash, mail};
use crate::core::{identity::valid_id, storage::ErrorContext};
use base64::{Engine, engine::general_purpose::STANDARD};
use mail::{Data, Provider, Snapshot};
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
        let provider = account(objects, &id)?.provider;
        if !bounded(&scope, 4096 + 7) || encoded.len() > 32768 {
            return Err("invalid mail cursor bounds".into());
        }
        if provider == Provider::Gmail {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct GmailCursor {
                format: u8,
                history_id: String,
            }
            let cursor: GmailCursor =
                serde_json::from_str(&encoded).context("invalid Gmail cursor JSON")?;
            if scope != "gmail"
                || cursor.format != 1
                || !mail::providers::gmail::valid_history_id(&cursor.history_id)
            {
                return Err("invalid Gmail history cursor".into());
            }
            continue;
        }
        if provider == Provider::Hosted {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct LegacyCursor {
                uid_validity: u32,
                next_uid: u32,
            }
            let cursor: LegacyCursor =
                serde_json::from_str(&encoded).context("invalid hosted cursor")?;
            if cursor.uid_validity==0||cursor.next_uid==0||!objects.values().any(|s|matches!(&s.data,Some(Data::Folder(f)) if f.account_id==id&&scope==format!("folder:{}",f.remote_id))){return Err("invalid hosted cursor binding".into());}
            continue;
        }
        if provider != Provider::Graph {
            return Err("unexpected mail cursor provider".into());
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
    let mut query=c.prepare("SELECT state_hash,account_id,account_version,provider,owner_session_hash,receipt_namespace,generation,private_json,expires_at,consumed FROM mail_authorizations").context("cannot inspect mail authorizations")?;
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
    if c.pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))
        .context("cannot read mail schema")?
        < 33
    {
        validate_provisions(c, objects)?;
    } else {
        validate_routes(c, objects)?;
    }
    validate_sync_runs(c, objects)?;
    if c.pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))
        .context("cannot read mail schema")?
        >= 34
    {
        crate::core::storage::no_violations(c,"SELECT count(*) FROM mail_deleted_deliveries WHERE
            source_hash GLOB '*[^0-9a-f]*' OR mime_hash GLOB '*[^0-9a-f]*' OR envelope_hash GLOB '*[^0-9a-f]*'")?;
    }
    Ok(())
}

fn validate_sync_runs(c: &Connection, objects: &BTreeMap<String, Snapshot>) -> Result<(), String> {
    let mut stmt = c.prepare("SELECT actor_id,request_id,account_id,generation,started_at,finished_at,state,error FROM mail_sync_runs")
        .context("cannot inspect mail sync runs")?;
    let mut rows = stmt.query([]).context("cannot read mail sync runs")?;
    while let Some(row) = rows.next().context("cannot read mail sync run")? {
        let actor: String = row.get(0).context("invalid mail sync actor")?;
        let request: String = row.get(1).context("invalid mail sync request")?;
        let id: String = row.get(2).context("invalid mail sync account")?;
        let generation: String = row.get(3).context("invalid mail sync generation")?;
        let started: i64 = row.get(4).context("invalid mail sync start")?;
        let finished: Option<i64> = row.get(5).context("invalid mail sync finish")?;
        let state: String = row.get(6).context("invalid mail sync state")?;
        let error: Option<String> = row.get(7).context("invalid mail sync error")?;
        account(objects, &id)?;
        if !valid_id(&actor)
            || !valid_id(&request)
            || !hash(&generation)
            || started <= 0
            || finished.is_some_and(|end| end < started)
            || ((state == "running") != finished.is_none())
            || !matches!(
                state.as_str(),
                "running" | "complete" | "failed" | "interrupted"
            )
            || (matches!(state.as_str(), "failed" | "interrupted") != error.is_some())
            || error.is_some_and(|e| {
                e.is_empty()
                    || e.len() > 80
                    || !e.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            })
        {
            return Err("invalid mail sync run".into());
        }
    }
    Ok(())
}

fn validate_provisions(c: &Connection, objects: &BTreeMap<String, Snapshot>) -> Result<(), String> {
    let mut query = c.prepare("SELECT account_id,request_id,actor_id,generation,base_version,address,encrypted_json,status,receipt_json FROM mail_hosted_provisions").context("cannot inspect hosted provisioning")?;
    let mut rows = query.query([]).context("cannot read hosted provisioning")?;
    while let Some(row) = rows
        .next()
        .context("cannot read hosted provisioning claim")?
    {
        let id: String = row.get(0).context("invalid provisioning account")?;
        let request: String = row.get(1).context("invalid provisioning request")?;
        let actor: String = row.get(2).context("invalid provisioning actor")?;
        let generation: String = row.get(3).context("invalid provisioning generation")?;
        let base: i64 = row.get(4).context("invalid provisioning version")?;
        let address: String = row.get(5).context("invalid provisioning address")?;
        let encoded: String = row.get(6).context("invalid provisioning envelope")?;
        let status: String = row.get(7).context("invalid provisioning status")?;
        let receipt: Option<String> = row.get(8).context("invalid provisioning receipt")?;
        if account(objects, &id)?.provider != Provider::Hosted
            || !valid_id(&request)
            || !valid_id(&actor)
            || !hash(&generation)
            || base < 1
            || !objects.get(&id).is_some_and(|s| s.version >= base)
            || !mail::rules::valid_address(&address)
        {
            return Err("invalid hosted provisioning binding".into());
        }
        c.query_row(
            "SELECT 1 FROM receipt_namespaces WHERE id=?1",
            [&actor],
            |_| Ok(()),
        )
        .context("missing hosted provisioning receipt namespace")?;
        let base_json:String=c.query_row("SELECT mail_data FROM object_changes WHERE entity_type='mail' AND mail_id=?1 AND version=?2",(&id,base),|r|r.get(0)).context("missing hosted provisioning base history")?;
        let base_snapshot: Snapshot =
            serde_json::from_str(&base_json).context("invalid hosted provisioning base")?;
        if !base_snapshot.valid()
            || base_snapshot.id != id
            || base_snapshot.version != base
            || !matches!(&base_snapshot.data,Some(Data::Account(a)) if a.provider==Provider::Hosted&&a.enabled&&a.remote_id.is_none())
        {
            return Err("invalid hosted provisioning base binding".into());
        }
        encrypted_envelope(&encoded)?;
        match (status.as_str(), receipt) {
            ("pending", None) => {}
            ("complete", Some(encoded)) => {
                let receipt: serde_json::Value = serde_json::from_str(&encoded)
                    .context("invalid hosted provisioning receipt")?;
                if receipt.as_object().is_none_or(|v| v.len() != 2) {
                    return Err("invalid hosted receipt shape".into());
                }
                let snapshot: Snapshot = serde_json::from_value(receipt["mail"].clone())
                    .context("invalid hosted receipt snapshot")?;
                let sequence = receipt["sequence"]
                    .as_i64()
                    .filter(|s| *s > 0)
                    .ok_or("invalid hosted receipt sequence")?;
                if !snapshot.valid()
                    || snapshot.id != id
                    || snapshot.version != base.checked_add(1).ok_or("invalid hosted version")?
                    || !matches!(&snapshot.data, Some(Data::Account(a)) if a.provider==Provider::Hosted && a.address.as_deref()==Some(address.as_str()) && a.remote_id.as_deref()==Some(address.as_str()) && a.status=="ready")
                {
                    return Err("inconsistent hosted provisioning receipt".into());
                }
                let (history, owner): (String, String) = c.query_row("SELECT mail_data,receipt_namespace FROM object_changes WHERE sequence=?1 AND entity_type='mail'", [sequence], |r| Ok((r.get(0)?,r.get(1)?))).context("missing hosted provisioning history")?;
                if serde_json::from_str::<Snapshot>(&history).context("invalid hosted history")?
                    != snapshot
                    || owner != actor
                {
                    return Err("hosted provisioning receipt differs from history".into());
                }
            }
            _ => return Err("invalid hosted provisioning state".into()),
        }
    }
    Ok(())
}

fn validate_routes(c: &Connection, objects: &BTreeMap<String, Snapshot>) -> Result<(), String> {
    let mut expected = BTreeMap::new();
    for (id, s) in objects {
        if let Some(Data::Account(a)) = &s.data
            && a.provider == Provider::Cloudflare
            && a.status == "ready"
        {
            expected.insert(
                id.clone(),
                (
                    a.address.clone().ok_or("missing inbound address")?,
                    a.enabled,
                ),
            );
        }
    }
    let mut query = c
        .prepare("SELECT account_id,address,enabled_since_ms FROM mail_inbound_routes")
        .context("cannot inspect inbound routes")?;
    let mut rows = query.query([]).context("cannot read inbound routes")?;
    while let Some(row) = rows.next().context("cannot read inbound route")? {
        let id: String = row.get(0).context("invalid inbound account")?;
        let address: String = row.get(1).context("invalid inbound address")?;
        let since: Option<i64> = row.get(2).context("invalid activation time")?;
        if since.is_some_and(|ms| ms <= 0)
            || expected.remove(&id) != Some((address, since.is_some()))
        {
            return Err("inconsistent inbound route".into());
        }
    }
    if !expected.is_empty() {
        return Err("missing inbound route".into());
    }
    Ok(())
}
