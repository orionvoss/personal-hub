//! Account provisioning freezes credentials before contacting Mox. Repeating a
//! request resumes the same account/password and replays the recorded receipt.
use super::{
    config::Config,
    effects,
    model::*,
    oauth,
    providers::hosted::{Credentials, Hosted},
    secrets::Secrets,
    storage,
};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential, Device},
    storage::Database,
    sync,
};
use axum::http::HeaderMap;
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Provision {
    pub(crate) request_id: String,
    pub(crate) base_version: i64,
    pub(crate) address: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Authorize {
    pub(crate) address: String,
    #[serde(default)]
    pub(crate) password: String,
}
fn gate(headers: &HeaderMap, device: &Device) -> Result<(), ApiError> {
    sync::check_generation(headers, device)?;
    device.sync_scope.check_entity("mail")?;
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    Ok(())
}
fn available(s: &Snapshot) -> Result<&AccountData, ApiError> {
    match s.data.as_ref() {
        Some(Data::Account(a)) if a.provider == Provider::Hosted && a.enabled => Ok(a),
        _ => Err(ApiError::bad_request("mail_account_unavailable")),
    }
}
fn encrypted(secrets: &Secrets, id: &str, c: &Credentials) -> Result<String, ApiError> {
    let token = serde_json::to_string(c).map_err(|_| ApiError::internal())?;
    secrets
        .seal(id, "hosted", &json!({"token":token}))
        .map_err(oauth::provider_error)
}
fn decrypt(secrets: &Secrets, id: &str, value: &str) -> Result<Credentials, ApiError> {
    let value = secrets
        .open(id, "hosted", value)
        .map_err(oauth::provider_error)?;
    Hosted::credentials(value["token"].as_str().ok_or_else(ApiError::internal)?)
        .map_err(oauth::provider_error)
}

pub(crate) async fn provision(
    db: Arc<Database>,
    headers: HeaderMap,
    id: String,
    body: Provision,
) -> Result<Reply, ApiError> {
    if !identity::valid_id(&body.request_id) || body.base_version < 1 {
        return Err(ApiError::bad_request("mail_invalid_request"));
    }
    let config = Config::load().map_err(oauth::provider_error)?;
    let hosted = Hosted::new(&config).map_err(oauth::provider_error)?;
    if !hosted.allowed_address(&body.address) {
        return Err(ApiError::bad_request("mail_hosted_address_not_allowed"));
    }
    let secrets = Secrets::load(&config).map_err(oauth::provider_error)?;
    // A definite pre-existing foreign account is a correctable rejection before
    // we persist a claim. Replays skip this preflight and resume their own claim.
    let preflight_id = id.clone();
    let preflight_version = body.base_version;
    let preflight_headers = headers.clone();
    let claimed = identity::authorized(
        db.clone(),
        Credential::from_headers(&headers)?,
        move |tx, device| {
            gate(&preflight_headers, &device)?;
            let snapshot = storage::load(tx, &preflight_id)?
                .ok_or_else(|| ApiError::not_found("mail_account_not_found"))?;
            let account = available(&snapshot)?;
            let claimed: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM mail_hosted_provisions WHERE account_id=?1)",
                [&preflight_id],
                |r| r.get(0),
            )?;
            if !claimed {
                if snapshot.version != preflight_version {
                    return Err(ApiError::conflict("mail_account_changed"));
                }
                if account.remote_id.is_some() {
                    return Err(ApiError::conflict("mail_account_already_connected"));
                }
            }
            Ok(claimed)
        },
    )
    .await?;
    if !claimed {
        hosted
            .check_address_available(&id, &body.address)
            .await
            .map_err(|e| {
                if e.code == "mail_hosted_address_in_use" {
                    ApiError::conflict("mail_hosted_address_in_use")
                } else {
                    oauth::provider_error(e)
                }
            })?;
    }
    let candidate = encrypted(
        &secrets,
        &id,
        &Credentials {
            address: body.address.clone(),
            password: effects::random_id()?,
        },
    )?;
    let credential = Credential::from_headers(&headers)?;
    let binding = credential.oauth_session_binding();
    let key = id.clone();
    let request = body.request_id.clone();
    let address = body.address.clone();
    let (actor,generation,frozen,receipt)=identity::authorized(db.clone(),credential,move|tx,device|{
        gate(&headers,&device)?;
        let snapshot=storage::load(tx,&key)?.ok_or_else(||ApiError::not_found("mail_account_not_found"))?;
        let account=available(&snapshot)?;
        let existing=tx.query_row("SELECT request_id,actor_id,generation,base_version,address,encrypted_json,receipt_json FROM mail_hosted_provisions WHERE account_id=?1",[&key],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?,r.get::<_,String>(4)?,r.get::<_,String>(5)?,r.get::<_,Option<String>>(6)?))).optional()?;
        if let Some((saved,actor,generation,version,address0,envelope,receipt))=existing{
            if saved!=request||actor!=device.device_id||generation!=device.sync_generation||version!=body.base_version||address0!=address{return Err(ApiError::conflict("mail_hosted_provision_mismatch"));}
            return Ok((actor,generation,envelope,receipt));
        }
        if snapshot.version!=body.base_version{return Err(ApiError::conflict("mail_account_changed"));}
        if account.remote_id.is_some(){return Err(ApiError::conflict("mail_account_already_connected"));}
        tx.execute("INSERT INTO mail_hosted_provisions(account_id,request_id,actor_id,generation,base_version,address,encrypted_json,status,receipt_json) VALUES(?1,?2,?3,?4,?5,?6,?7,'pending',NULL)",(&key,&request,&device.device_id,&device.sync_generation,body.base_version,address,&candidate))?;
        Ok((device.device_id,device.sync_generation,candidate,None))
    }).await?;
    if let Some(receipt) = receipt {
        return Ok(Reply::ok(
            serde_json::from_str::<Value>(&receipt).map_err(|_| ApiError::internal())?,
        ));
    }
    // Once the claim is durable, no provider failure is a definitive rejection:
    // the account may already exist. Preserve the client's frozen request.
    let credentials = decrypt(&secrets, &id, &frozen).map_err(|_| ApiError::internal())?;
    hosted
        .provision(&id, credentials.clone())
        .await
        .map_err(|_| ApiError::internal())?;
    hosted
        .authorize(credentials.clone())
        .await
        .map_err(|_| ApiError::internal())?;
    storage::internal(db,move|tx|{
        let device=identity::authorize_oauth_session(tx,&binding,&actor)?;
        if device.sync_generation!=generation{return Err(ApiError::conflict("sync_generation_mismatch"));}
        if device.baseline_required{return Err(ApiError::conflict("baseline_required"));}
        let (status,receipt)=tx.query_row("SELECT status,receipt_json FROM mail_hosted_provisions WHERE account_id=?1",[&id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?)))?;
        if status=="complete" {return Ok(Reply::ok(serde_json::from_str::<Value>(&receipt.ok_or_else(ApiError::internal)?).map_err(|_|ApiError::internal())?));}
        let result=publish(tx,&id,body.base_version,&actor,&credentials.address,&frozen)?;
        tx.execute("UPDATE mail_hosted_provisions SET status='complete',receipt_json=?2 WHERE account_id=?1",(&id,result.to_string()))?;
        Ok(Reply::ok(result))
    }).await.map_err(|_|ApiError::internal())
}

pub(crate) async fn authorize(
    db: Arc<Database>,
    headers: HeaderMap,
    id: String,
    body: Authorize,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    let binding = credential.oauth_session_binding();
    let key = id.clone();
    let expected_address = body.address.clone();
    let (version,actor,generation,owned)=identity::authorized(db.clone(),credential,move|tx,device|{
        gate(&headers,&device)?;let s=storage::load(tx,&key)?.ok_or_else(||ApiError::not_found("mail_account_not_found"))?;
        let a=available(&s)?;
        if a.address.as_ref().is_some_and(|a|a!=&expected_address){return Err(ApiError::conflict("mail_account_identity_mismatch"));}
        let owned=tx.query_row("SELECT encrypted_json FROM mail_hosted_provisions WHERE account_id=?1 AND status='complete'",[&key],|r|r.get::<_,String>(0)).optional()?;
        Ok((s.version,device.device_id,device.sync_generation,owned))
    }).await?;
    let config = Config::load().map_err(oauth::provider_error)?;
    let hosted = Hosted::new(&config).map_err(oauth::provider_error)?;
    let secrets = Secrets::load(&config).map_err(oauth::provider_error)?;
    let c = if body.password.is_empty() {
        let c = decrypt(
            &secrets,
            &id,
            &owned.ok_or_else(|| ApiError::bad_request("mail_hosted_password_required"))?,
        )?;
        if c.address != body.address {
            return Err(ApiError::conflict("mail_account_identity_mismatch"));
        }
        c
    } else {
        Credentials {
            address: body.address,
            password: body.password,
        }
    };
    hosted
        .authorize(c.clone())
        .await
        .map_err(oauth::provider_error)?;
    let envelope = encrypted(&secrets, &id, &c)?;
    storage::internal(db, move |tx| {
        let device = identity::authorize_oauth_session(tx, &binding, &actor)?;
        if device.sync_generation != generation {
            return Err(ApiError::conflict("sync_generation_mismatch"));
        }
        if device.baseline_required {
            return Err(ApiError::conflict("baseline_required"));
        }
        Ok(Reply::ok(publish(
            tx, &id, version, &actor, &c.address, &envelope,
        )?))
    })
    .await
}
fn publish(
    tx: &rusqlite::Transaction<'_>,
    id: &str,
    version: i64,
    actor: &str,
    address: &str,
    envelope: &str,
) -> Result<Value, ApiError> {
    let mut s =
        storage::load(tx, id)?.ok_or_else(|| ApiError::not_found("mail_account_not_found"))?;
    available(&s)?;
    if s.version != version {
        return Err(ApiError::conflict("mail_account_changed"));
    }
    let Some(Data::Account(a)) = &mut s.data else {
        return Err(ApiError::internal());
    };
    if a.remote_id.as_ref().is_some_and(|id| id != address) {
        return Err(ApiError::conflict("mail_account_identity_mismatch"));
    }
    a.remote_id = Some(address.into());
    a.address = Some(address.into());
    a.status = "ready".into();
    a.error = None;
    s.version = s.version.checked_add(1).ok_or_else(ApiError::internal)?;
    tx.execute("INSERT INTO mail_credentials(account_id,revision,encrypted_json) VALUES(?1,1,?2) ON CONFLICT(account_id) DO UPDATE SET revision=mail_credentials.revision+1,encrypted_json=excluded.encrypted_json",(id,envelope))?;
    effects::apply_effect(
        tx,
        actor,
        Effect {
            id: effects::random_id()?,
            account_id: id.into(),
            operation_id: None,
            kind: "authorization".into(),
            updates: vec![s.clone()],
        },
    )?;
    Ok(json!({"mail":s,"sequence":storage::high(tx)?}))
}
