use super::{
    config::Config,
    effects,
    model::*,
    providers::{self, cloud::Cloud, gmail::Gmail, graph::Graph},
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
pub(crate) fn provider_error(error: providers::ProviderError) -> ApiError {
    ApiError::bad_request(error.code)
}
pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
fn state_hash(raw: &str) -> Result<String, ApiError> {
    if raw.len() != 64 || !super::rules::hash(raw) {
        return Err(ApiError::bad_request("mail_invalid_authorization_state"));
    }
    Ok(storage::hash_bytes(raw.as_bytes()))
}
#[derive(Clone)]
struct Authorization {
    account_id: String,
    account_version: i64,
    provider: Provider,
    session: Vec<u8>,
    client_id: String,
    generation: String,
    private: String,
}
fn check_client_scope(device: &Device) -> Result<(), ApiError> {
    device.sync_scope.check_entity("mail")?;
    if device.sync_scope.as_str() != "all" && device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    Ok(())
}
async fn account(
    db: Arc<Database>,
    headers: HeaderMap,
    id: String,
) -> Result<(Snapshot, Device, [u8; 32]), ApiError> {
    let credential = Credential::from_headers(&headers)?;
    let binding = credential.oauth_session_binding();
    identity::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        check_client_scope(&device)?;
        let s =
            storage::load(tx, &id)?.ok_or_else(|| ApiError::not_found("mail_account_not_found"))?;
        if !matches!(&s.data,Some(Data::Account(d)) if d.enabled) {
            return Err(ApiError::bad_request("mail_account_unavailable"));
        }
        Ok((s, device, binding))
    })
    .await
}
async fn save_state(
    db: Arc<Database>,
    snapshot: Snapshot,
    device: Device,
    binding: [u8; 32],
    provider: Provider,
    private: String,
) -> Result<String, ApiError> {
    let raw = effects::random_id()?;
    let hash = state_hash(&raw)?;
    storage::internal(db,move|tx|{
        let current=identity::authorize_oauth_session(tx,&binding,&device.device_id)?;
        check_client_scope(&current)?;
        if current.sync_generation!=device.sync_generation{return Err(ApiError::conflict("sync_generation_mismatch"));}
        if storage::load(tx,&snapshot.id)?.is_none_or(|s|s.version!=snapshot.version){return Err(ApiError::conflict("mail_account_changed"));}
        tx.execute("INSERT INTO mail_authorizations(state_hash,account_id,account_version,provider,owner_session_hash,client_id,generation,private_json,expires_at,consumed) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,0)",(hash,&snapshot.id,snapshot.version,provider.as_str(),binding.as_slice(),&device.device_id,&device.sync_generation,private,now()+600))?;Ok(())
    }).await?;
    Ok(raw)
}
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct Start {
    pub(crate) return_to: Option<String>,
}
pub(crate) async fn start(
    db: Arc<Database>,
    headers: HeaderMap,
    id: String,
    body: Start,
) -> Result<Reply, ApiError> {
    let (s, device, binding) = account(db.clone(), headers, id).await?;
    let Some(Data::Account(a)) = &s.data else {
        return Err(ApiError::internal());
    };
    if !matches!(a.provider, Provider::Graph | Provider::Gmail) {
        return Err(ApiError::bad_request("mail_provider_mismatch"));
    }
    let config = Config::load().map_err(provider_error)?;
    let provider = a.provider;
    if body
        .return_to
        .as_deref()
        .is_some_and(|value| value != "android_mail")
    {
        return Err(ApiError::bad_request("mail_invalid_return_target"));
    }
    let secrets = Secrets::load(&config).map_err(provider_error)?;
    let (verifier, challenge) = providers::graph::pkce().map_err(provider_error)?;
    let private = secrets
        .seal(
            &s.id,
            provider.as_str(),
            &json!({"verifier":verifier,"return_to":body.return_to}),
        )
        .map_err(provider_error)?;
    let state = save_state(db, s, device, binding, provider, private).await?;
    let url = match provider {
        Provider::Graph => Graph::new(&config)
            .map_err(provider_error)?
            .authorization_url(&state, &challenge),
        Provider::Gmail => Gmail::new(&config)
            .map_err(provider_error)?
            .authorization_url(&state, &challenge),
        _ => return Err(ApiError::bad_request("mail_provider_mismatch")),
    }
    .map_err(provider_error)?;
    Ok(Reply::ok(json!({"authorization_url":url})))
}
fn consume(
    tx: &rusqlite::Transaction<'_>,
    raw: &str,
    provider: Provider,
    binding: Option<&[u8]>,
) -> Result<Authorization, ApiError> {
    let hash = state_hash(raw)?;
    let value=tx.query_row("SELECT account_id,account_version,provider,owner_session_hash,client_id,generation,private_json,expires_at,consumed FROM mail_authorizations WHERE state_hash=?1",[&hash],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,Vec<u8>>(3)?,r.get::<_,String>(4)?,r.get::<_,String>(5)?,r.get::<_,String>(6)?,r.get::<_,i64>(7)?,r.get::<_,bool>(8)?))).optional()?.ok_or_else(||ApiError::bad_request("mail_invalid_authorization_state"))?;
    if value.2 != provider.as_str()
        || value.7 <= now()
        || value.8
        || binding.is_some_and(|b| b != value.3)
    {
        return Err(ApiError::bad_request("mail_invalid_authorization_state"));
    }
    let device = identity::authorize_oauth_session(tx, &value.3, &value.4)?;
    check_client_scope(&device)?;
    if device.sync_generation != value.5 {
        return Err(ApiError::conflict("sync_generation_mismatch"));
    }
    tx.execute(
        "UPDATE mail_authorizations SET consumed=1 WHERE state_hash=?1",
        [hash],
    )?;
    Ok(Authorization {
        account_id: value.0,
        account_version: value.1,
        provider,
        session: value.3,
        client_id: value.4,
        generation: value.5,
        private: value.6,
    })
}
async fn publish(
    db: Arc<Database>,
    auth: Authorization,
    remote_id: String,
    address: String,
    encrypted: String,
) -> Result<Reply, ApiError> {
    storage::internal(db,move|tx|{
        let actor=identity::authorize_oauth_session(tx,&auth.session,&auth.client_id)?;
        check_client_scope(&actor)?;
        if actor.sync_generation!=auth.generation{return Err(ApiError::conflict("sync_generation_mismatch"));}
        let mut s=storage::load(tx,&auth.account_id)?.ok_or_else(||ApiError::not_found("mail_account_not_found"))?;
        if s.version!=auth.account_version{return Err(ApiError::conflict("mail_account_changed"));}
        let Some(Data::Account(a))=&mut s.data else{return Err(ApiError::bad_request("mail_kind_mismatch"));};
        if a.provider!=auth.provider||!a.enabled||a.remote_id.as_ref().is_some_and(|id|id!=&remote_id){return Err(ApiError::conflict("mail_account_identity_mismatch"));}
        a.remote_id=Some(remote_id);a.address=Some(address);a.status="ready".into();a.error=None;s.version=s.version.checked_add(1).ok_or_else(ApiError::internal)?;
        tx.execute("INSERT INTO mail_credentials(account_id,revision,encrypted_json) VALUES(?1,1,?2) ON CONFLICT(account_id) DO UPDATE SET revision=mail_credentials.revision+1,encrypted_json=excluded.encrypted_json",(&s.id,encrypted))?;
        effects::apply_effect(tx,&actor.device_id,Effect{id:effects::random_id()?,account_id:s.id.clone(),operation_id:None,kind:"authorization".into(),updates:vec![s.clone()]})?;
        Ok(Reply::ok(json!({"mail":s,"sequence":storage::high(tx)?})))
    }).await
}
#[derive(Deserialize)]
pub(crate) struct Callback {
    pub(crate) state: String,
    pub(crate) code: Option<String>,
    pub(crate) error: Option<String>,
}
pub(crate) async fn callback(db: Arc<Database>, q: Callback) -> Result<&'static str, ApiError> {
    let auth = storage::internal(db.clone(), move |tx| {
        let hash = state_hash(&q.state)?;
        let provider: String = tx
            .query_row(
                "SELECT provider FROM mail_authorizations WHERE state_hash=?1",
                [hash],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| ApiError::bad_request("mail_invalid_authorization_state"))?;
        let provider = match provider.as_str() {
            "graph" => Provider::Graph,
            "gmail" => Provider::Gmail,
            _ => return Err(ApiError::bad_request("mail_provider_mismatch")),
        };
        consume(tx, &q.state, provider, None)
    })
    .await?;
    let config = Config::load().map_err(provider_error)?;
    let secrets = Secrets::load(&config).map_err(provider_error)?;
    let private = secrets
        .open(&auth.account_id, auth.provider.as_str(), &auth.private)
        .map_err(provider_error)?;
    let android = private["return_to"].as_str() == Some("android_mail");
    let result = complete_callback(db, auth, q.code, q.error, config, secrets, private).await;
    Ok(match (android, result.is_ok()) {
        (true, true) => "dev.personalhub.mail://oauth/complete?authorization=complete",
        (true, false) => "dev.personalhub.mail://oauth/complete?authorization=failed",
        (false, true) => "/mail?authorization=complete",
        (false, false) => "/mail?authorization=failed",
    })
}
async fn complete_callback(
    db: Arc<Database>,
    auth: Authorization,
    code: Option<String>,
    error: Option<String>,
    config: Config,
    secrets: Secrets,
    private: Value,
) -> Result<(), ApiError> {
    if error.is_some() {
        return Err(ApiError::bad_request("mail_authorization_denied"));
    }
    let code = code.ok_or_else(|| ApiError::bad_request("mail_authorization_code_missing"))?;
    if code.len() > 16 * 1024 {
        return Err(ApiError::bad_request("mail_authorization_code_invalid"));
    }
    let verifier = private["verifier"]
        .as_str()
        .ok_or_else(ApiError::internal)?;
    let (tokens, identity) = match auth.provider {
        Provider::Graph => {
            let graph = Graph::new(&config).map_err(provider_error)?;
            let tokens = graph
                .exchange_code(&code, verifier)
                .await
                .map_err(provider_error)?;
            let identity = graph
                .identity(&tokens.access_token)
                .await
                .map_err(provider_error)?;
            (tokens, identity)
        }
        Provider::Gmail => {
            let gmail = Gmail::new(&config).map_err(provider_error)?;
            let tokens = gmail
                .exchange_code(&code, verifier)
                .await
                .map_err(provider_error)?;
            let identity = gmail
                .identity(&tokens.access_token)
                .await
                .map_err(provider_error)?;
            (tokens, identity)
        }
        _ => return Err(ApiError::bad_request("mail_provider_mismatch")),
    };
    let encrypted = secrets
        .seal(
            &auth.account_id,
            auth.provider.as_str(),
            &serde_json::to_value(tokens).map_err(|_| ApiError::internal())?,
        )
        .map_err(provider_error)?;
    publish(db, auth, identity.id, identity.address, encrypted).await?;
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CloudLogin {
    pub(crate) email: String,
    pub(crate) password: String,
}
pub(crate) async fn cloud_authorize(
    db: Arc<Database>,
    headers: HeaderMap,
    id: String,
    body: CloudLogin,
) -> Result<Reply, ApiError> {
    let (s, device, binding) = account(db.clone(), headers, id).await?;
    let Some(Data::Account(a)) = &s.data else {
        return Err(ApiError::internal());
    };
    if a.provider != Provider::CloudMail {
        return Err(ApiError::bad_request("mail_provider_mismatch"));
    }
    let config = Config::load().map_err(provider_error)?;
    let secrets = Secrets::load(&config).map_err(provider_error)?;
    let cloud = Cloud::new(&config, &a.config_id).map_err(provider_error)?;
    let token = cloud
        .login(&body.email, &body.password)
        .await
        .map_err(provider_error)?;
    let accounts = cloud.accounts(&token).await.map_err(provider_error)?;
    let accounts: Vec<_> = accounts
        .into_iter()
        .map(|a| json!({"id":a.id,"address":a.address,"name":a.name}))
        .collect();
    let private = secrets
        .seal(
            &s.id,
            "cloud_mail",
            &json!({"token":token,"accounts":accounts}),
        )
        .map_err(provider_error)?;
    let ticket = save_state(db, s, device, binding, Provider::CloudMail, private).await?;
    Ok(Reply::ok(json!({"ticket":ticket,"accounts":accounts})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CloudSelect {
    pub(crate) ticket: String,
    pub(crate) remote_account_id: String,
}
pub(crate) async fn cloud_select(
    db: Arc<Database>,
    headers: HeaderMap,
    id: String,
    body: CloudSelect,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    let binding = credential.oauth_session_binding();
    let auth = identity::authorized(db.clone(), credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        check_client_scope(&device)?;
        let auth = consume(tx, &body.ticket, Provider::CloudMail, Some(&binding))?;
        if auth.account_id != id {
            return Err(ApiError::bad_request("mail_authorization_account_mismatch"));
        }
        Ok(auth)
    })
    .await?;
    let config = Config::load().map_err(provider_error)?;
    let secrets = Secrets::load(&config).map_err(provider_error)?;
    let private = secrets
        .open(&auth.account_id, "cloud_mail", &auth.private)
        .map_err(provider_error)?;
    let chosen = private["accounts"]
        .as_array()
        .and_then(|a| a.iter().find(|v| v["id"] == body.remote_account_id))
        .ok_or_else(|| ApiError::bad_request("mail_account_not_authorized"))?;
    let token = private["token"].as_str().ok_or_else(ApiError::internal)?;
    let encrypted = secrets
        .seal(&auth.account_id, "cloud_mail", &json!({"token":token}))
        .map_err(provider_error)?;
    publish(
        db,
        auth,
        body.remote_account_id,
        chosen["address"]
            .as_str()
            .ok_or_else(ApiError::internal)?
            .into(),
        encrypted,
    )
    .await
}
pub(crate) async fn credentials(
    db: Arc<Database>,
    account_id: String,
    a: &AccountData,
) -> Result<Value, ApiError> {
    credentials_with_refresh(db, account_id, a, false).await
}
pub(crate) async fn credentials_with_refresh(
    db: Arc<Database>,
    account_id: String,
    a: &AccountData,
    force_refresh: bool,
) -> Result<Value, ApiError> {
    let id = account_id.clone();
    let (revision, encoded) = storage::internal(db.clone(), move |tx| {
        tx.query_row(
            "SELECT revision,encrypted_json FROM mail_credentials WHERE account_id=?1",
            [id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
        .ok_or_else(|| ApiError::bad_request("mail_authorization_required"))
    })
    .await?;
    let config = Config::load().map_err(provider_error)?;
    let secrets = Secrets::load(&config).map_err(provider_error)?;
    let data = secrets
        .open(&account_id, a.provider.as_str(), &encoded)
        .map_err(provider_error)?;
    if !matches!(a.provider, Provider::Graph | Provider::Gmail) {
        return Ok(data);
    }
    let tokens: providers::Tokens =
        serde_json::from_value(data).map_err(|_| ApiError::internal())?;
    if !force_refresh && tokens.expires_at > now() + 60 {
        return serde_json::to_value(tokens).map_err(|_| ApiError::internal());
    }
    let refreshed = match a.provider {
        Provider::Graph => {
            Graph::new(&config)
                .map_err(provider_error)?
                .refresh(&tokens)
                .await
        }
        Provider::Gmail => {
            Gmail::new(&config)
                .map_err(provider_error)?
                .refresh(&tokens)
                .await
        }
        _ => return Err(ApiError::bad_request("mail_provider_mismatch")),
    }
    .map_err(provider_error)?;
    let data = serde_json::to_value(refreshed).map_err(|_| ApiError::internal())?;
    let encrypted = secrets
        .seal(&account_id, a.provider.as_str(), &data)
        .map_err(provider_error)?;
    storage::internal(db,move|tx|{let changed=tx.execute("UPDATE mail_credentials SET revision=revision+1,encrypted_json=?1 WHERE account_id=?2 AND revision=?3",(encrypted,account_id,revision))?;if changed!=1{return Err(ApiError::conflict("mail_authorization_changed"));}Ok(())}).await?;
    Ok(data)
}
