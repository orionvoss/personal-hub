use super::{
    AccountData, Action, Address, Attachment, Data, Effect, FolderData, Kind, Local, MessageData,
    OperationState, Provider, Snapshot, providers, storage,
};
use crate::core::{
    http::{ApiError, Reply},
    storage::Database,
};
use rusqlite::Transaction;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(crate) fn validate_effect(
    effect: &Effect,
    current: &BTreeMap<String, Snapshot>,
    blobs: &BTreeMap<String, u64>,
) -> Result<(), &'static str> {
    if !crate::core::identity::valid_id(&effect.id)
        || !crate::core::identity::valid_id(&effect.account_id)
        || !matches!(
            effect.kind.as_str(),
            "source" | "authorization" | "execution" | "recovery" | "delivery"
        )
        || effect.updates.is_empty()
        || effect.updates.len() > 250
    {
        return Err("invalid_mail_effect");
    }
    if !matches!(
        current
            .get(&effect.account_id)
            .and_then(|s| s.data.as_ref()),
        Some(Data::Account(_))
    ) {
        return Err("mail_account_not_found");
    }
    let mut seen = BTreeSet::new();
    for next in &effect.updates {
        let old = current.get(&next.id);
        if !next.valid()
            || !seen.insert(&next.id)
            || Some(next.version) != old.map_or(Some(1), |s| s.version.checked_add(1))
            || old.is_some_and(|s| s.deleted || s.kind != next.kind)
            || next.deleted
            || next.account_id() != Some(effect.account_id.as_str())
            || next
                .blob_refs()
                .iter()
                .any(|r| blobs.get(&r.hash) != Some(&r.bytes))
        {
            return Err("invalid_mail_effect");
        }
        if let Some(Data::Folder(d)) = &next.data
            && next.id != storage::source_id("folder", &d.account_id, &d.remote_id)
        {
            return Err("mail_effect_identity_mismatch");
        }
        if let Some(Data::Message(d)) = &next.data
            && next.id != storage::source_id("message", &d.account_id, &d.remote_id)
        {
            return Err("mail_effect_identity_mismatch");
        }
        match (&next.data, old.and_then(|s| s.data.as_ref())) {
            (Some(Data::Account(n)), Some(Data::Account(o)))
                if matches!(
                    effect.kind.as_str(),
                    "authorization" | "source" | "execution"
                ) =>
            {
                if n.provider != o.provider
                    || n.config_id != o.config_id
                    || n.label != o.label
                    || n.enabled != o.enabled
                    || o.remote_id
                        .as_ref()
                        .is_some_and(|id| n.remote_id.as_ref() != Some(id))
                {
                    return Err("mail_effect_identity_mismatch");
                }
            }
            (Some(Data::Folder(n)), Some(Data::Folder(o))) if effect.kind == "source" => {
                if n.remote_id != o.remote_id || n.account_id != o.account_id {
                    return Err("mail_effect_identity_mismatch");
                }
            }
            (Some(Data::Folder(_)), None) if effect.kind == "source" => {}
            (Some(Data::Message(n)), Some(Data::Message(o))) if effect.kind == "source" => {
                if n.account_id != o.account_id || n.remote_id != o.remote_id || n.local != o.local
                {
                    return Err("mail_effect_local_overwrite");
                }
            }
            (Some(Data::Message(n)), None)
                if effect.kind == "source" && n.local == Local::default() => {}
            (Some(Data::Operation(n)), Some(Data::Operation(o)))
                if matches!(
                    effect.kind.as_str(),
                    "execution" | "recovery" | "source" | "delivery"
                ) =>
            {
                if effect.operation_id.as_deref() != Some(next.id.as_str())
                    || n.account_id != o.account_id
                    || n.action != o.action
                    || n.actor_id != o.actor_id
                    || n.frozen_draft != o.frozen_draft
                    || n.base_message != o.base_message
                    || o.remote_draft_id
                        .as_ref()
                        .is_some_and(|id| n.remote_draft_id.as_ref() != Some(id))
                {
                    return Err("mail_effect_identity_mismatch");
                }
                let observed =
                    matches!(o.state, OperationState::Unknown | OperationState::Accepted)
                        && n.state == OperationState::Confirmed
                        && effect.kind == "source"
                        && matches!(o.action, Action::Send { .. })
                        && o.remote_ids
                            .iter()
                            .chain(o.remote_draft_id.iter())
                            .any(|id| {
                                matches!(
                                    current
                                        .get(&storage::source_id("message", &o.account_id, id))
                                        .and_then(|s| s.data.as_ref()),
                                    Some(Data::Message(m))
                                        if m.account_id == o.account_id
                                            && !m.is_draft
                                            && !m.remote_missing
                                            && m.sent_at.is_some()
                                )
                            });
                let allowed = if effect.kind == "delivery" {
                    matches!(
                        current
                            .get(&effect.account_id)
                            .and_then(|s| s.data.as_ref()),
                        Some(Data::Account(a)) if a.provider == Provider::Hosted
                    ) && matches!(o.action, Action::Send { .. })
                        && matches!(o.state, OperationState::Accepted | OperationState::Unknown)
                        && !o.remote_ids.is_empty()
                        && o.remote_ids == n.remote_ids
                        && o.remote_ids.iter().all(|id| {
                            id.strip_prefix("queue:")
                                .and_then(|v| v.parse::<u64>().ok())
                                .is_some_and(|v| v > 0)
                        })
                        && matches!(
                            (n.state, n.phase.as_str()),
                            (
                                OperationState::Accepted,
                                "smtp_queued"
                                    | "smtp_deferred"
                                    | "smtp_partial_failure"
                                    | "smtp_unobserved"
                            ) | (OperationState::Confirmed, "smtp_delivered")
                                | (OperationState::Failed, "smtp_failed")
                        )
                } else if effect.kind == "recovery" {
                    o.state == OperationState::InFlight && n.state == OperationState::Unknown
                } else {
                    observed
                        || matches!(
                            (o.state, n.state),
                            (
                                OperationState::InFlight,
                                OperationState::InFlight
                                    | OperationState::Accepted
                                    | OperationState::Confirmed
                                    | OperationState::Failed
                                    | OperationState::Unknown
                                    | OperationState::Conflict
                            ) | (OperationState::Accepted, OperationState::Accepted)
                        )
                };
                if !allowed {
                    return Err("mail_invalid_operation_transition");
                }
            }
            _ => return Err("invalid_mail_effect"),
        }
    }
    Ok(())
}

pub(crate) fn apply_effect(
    tx: &Transaction<'_>,
    actor: &str,
    effect: Effect,
) -> Result<Reply, ApiError> {
    let reference = storage::high(tx)?;
    let mut current = BTreeMap::new();
    let mut blobs = BTreeMap::new();
    if let Some(account) = storage::load(tx, &effect.account_id)? {
        current.insert(account.id.clone(), account);
    }
    for s in &effect.updates {
        if let Some(old) = storage::load(tx, &s.id)? {
            current.insert(s.id.clone(), old);
        }
        for r in s.blob_refs() {
            let n: i64 = tx.query_row(
                "SELECT byte_length FROM mail_blobs WHERE hash=?1",
                [&r.hash],
                |row| row.get(0),
            )?;
            blobs.insert(r.hash, u64::try_from(n).map_err(|_| ApiError::internal())?);
        }
    }
    for s in &effect.updates {
        if let Some(Data::Operation(op)) = &s.data {
            for id in op.remote_ids.iter().chain(op.remote_draft_id.iter()) {
                if let Some(message) =
                    storage::load(tx, &storage::source_id("message", &op.account_id, id))?
                {
                    current.insert(message.id.clone(), message);
                }
            }
        }
    }
    validate_effect(&effect, &current, &blobs).map_err(ApiError::bad_request)?;
    let mut changes = vec![];
    for next in &effect.updates {
        let sequence = storage::store(tx, actor, next)?;
        changes.push(json!({"mail":next,"sequence":sequence}));
    }
    let response = json!({"effect_id":effect.id,"changes":changes});
    tx.execute("INSERT INTO mail_effect_receipts(id,account_id,operation_id,actor_device_id,reference_sequence,observation_json,response_json) VALUES(?1,?2,?3,?4,?5,?6,?7)",(&effect.id,&effect.account_id,&effect.operation_id,actor,reference,serde_json::to_string(&effect).map_err(|_|ApiError::internal())?,response.to_string()))?;
    Ok(Reply::ok(response))
}

pub(crate) fn random_id() -> Result<String, ApiError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| ApiError::internal())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn address(a: providers::Address) -> Address {
    Address {
        name: a.name,
        address: a.address,
    }
}

pub(crate) async fn folder(
    db: Arc<Database>,
    actor: String,
    account_id: String,
    remote: providers::RemoteFolder,
) -> Result<Snapshot, ApiError> {
    storage::internal(db, move |tx| {
        let id = storage::source_id("folder", &account_id, &remote.id);
        let old = storage::load(tx, &id)?;
        let data = Data::Folder(FolderData {
            account_id: account_id.clone(),
            remote_id: remote.id,
            parent_remote_id: remote.parent_id,
            display_name: remote.name,
            remote_missing: false,
        });
        if let Some(s) = &old
            && s.data.as_ref() == Some(&data)
        {
            return Ok(s.clone());
        }
        let next = Snapshot {
            id,
            kind: Kind::Folder,
            version: old.map_or(Ok(1), |s| {
                s.version.checked_add(1).ok_or_else(ApiError::internal)
            })?,
            deleted: false,
            data: Some(data),
        };
        apply_effect(
            tx,
            &actor,
            Effect {
                id: random_id()?,
                account_id,
                operation_id: None,
                kind: "source".into(),
                updates: vec![next.clone()],
            },
        )?;
        Ok(next)
    })
    .await
}

pub(crate) async fn message(
    db: Arc<Database>,
    actor: String,
    account_id: String,
    remote: providers::RemoteMessage,
) -> Result<Snapshot, ApiError> {
    if remote.byte_length() > providers::MAX_MESSAGE_BYTES {
        return Err(ApiError::bad_request("mail_message_limit"));
    }
    storage::internal(db,move|tx|{
        let id=storage::source_id("message",&account_id,&remote.id);let old=storage::load(tx,&id)?;
        let old_local=match old.as_ref().and_then(|s|s.data.as_ref()){Some(Data::Message(d))=>d.local.clone(),_=>Local::default()};
        let text=if remote.body_text.is_empty(){plain_html(&remote.body_html)}else{remote.body_text.clone()};
        let body=storage::put_blob(tx,&serde_json::to_vec(&json!({"text":text,"html":remote.body_html})).map_err(|_|ApiError::internal())?)?;
        let raw=storage::put_blob(tx,&serde_json::to_vec(&json!({"format":1,"message":remote.raw,"attachments":remote.attachments.iter().map(|a|&a.raw).collect::<Vec<_>>()})).map_err(|_|ApiError::internal())?)?;
        let mime=remote.mime.as_ref().map(|bytes|storage::put_blob(tx,bytes)).transpose()?;
        let mut attachments=vec![];
        for a in remote.attachments {let blob=a.bytes.as_ref().map(|b|storage::put_blob(tx,b)).transpose()?;let complete=a.complete&&blob.is_some();attachments.push(Attachment{remote_id:a.remote_id,name:a.name,content_type:a.content_type,byte_length:blob.as_ref().map_or(a.byte_length,|b|b.bytes),blob:blob.map(|b|b.hash),reference_url:a.reference_url,complete});}
        let requires_mime=matches!(storage::load(tx,&account_id)?.and_then(|s|s.data),Some(Data::Account(AccountData{provider:Provider::Graph|Provider::Gmail|Provider::Hosted,..})));
        let content_complete=attachments.iter().all(|a|a.complete)&&(!requires_mime||mime.is_some());
        let remote_folders = if remote.folder_ids.is_empty() { if remote.folder_id.is_empty() { vec![] } else { vec![remote.folder_id] } } else { remote.folder_ids };
        let mut folder_ids=vec![]; let mut updates=vec![];
        for remote_id in remote_folders.into_iter().collect::<std::collections::BTreeSet<_>>() {
            let folder_id=storage::source_id("folder",&account_id,&remote_id);
            if storage::load(tx,&folder_id)?.is_none(){updates.push(Snapshot{id:folder_id.clone(),kind:Kind::Folder,version:1,deleted:false,data:Some(Data::Folder(FolderData{account_id:account_id.clone(),remote_id:remote_id.clone(),parent_remote_id:None,display_name:remote_id,remote_missing:false}))});}
            folder_ids.push(folder_id);
        }
        let data=Data::Message(Box::new(MessageData{account_id:account_id.clone(),remote_id:remote.id,thread_id:remote.thread_id,folder_ids,remote_revision:remote.remote_revision,subject:remote.subject,from:remote.from.map(address),to:remote.to.into_iter().map(address).collect(),cc:remote.cc.into_iter().map(address).collect(),bcc:remote.bcc.into_iter().map(address).collect(),reply_to:remote.reply_to.into_iter().map(address).collect(),received_at:remote.received_at,sent_at:remote.sent_at,is_read:remote.is_read,is_draft:remote.is_draft,remote_missing:false,body:Some(body),raw:Some(raw),mime,attachments,content_complete,content_error:(!content_complete).then(||"mail_content_incomplete".into()),local:old_local}));
        if let Some(s)=&old && s.data.as_ref()==Some(&data)&&updates.is_empty(){return Ok(s.clone());}
        let next=Snapshot{id,kind:Kind::Message,version:old.map_or(Ok(1),|s|s.version.checked_add(1).ok_or_else(ApiError::internal))?,deleted:false,data:Some(data)};
        updates.push(next.clone());apply_effect(tx,&actor,Effect{id:random_id()?,account_id,operation_id:None,kind:"source".into(),updates})?;Ok(next)
    }).await
}

// This is a searchable plain-text projection, never an HTML sanitizer or renderer.
// The original HTML, source JSON, MIME and attachment bytes remain immutable blobs.
fn plain_html(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    let mut hidden: Option<String> = None;
    while !rest.is_empty() {
        if rest.starts_with('<') {
            let mut quote = None;
            let mut end = None;
            for (i, ch) in rest.char_indices().skip(1) {
                match (quote, ch) {
                    (None, '\'' | '"') => quote = Some(ch),
                    (Some(q), c) if q == c => quote = None,
                    (None, '>') => {
                        end = Some(i);
                        break;
                    }
                    _ => {}
                }
            }
            if let Some(end) = end {
                let tag = rest[1..end].trim().to_ascii_lowercase();
                let name = tag
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_end_matches('/');
                if matches!(name, "script" | "style" | "head") {
                    hidden = Some(name.into());
                } else if hidden.as_ref().is_some_and(|h| name == format!("/{h}")) {
                    hidden = None;
                }
                if hidden.is_none() {
                    out.push(' ');
                }
                rest = &rest[end + 1..];
                continue;
            }
            if hidden.is_none() {
                out.extend(rest.chars().filter(|c| *c != '\0'));
            }
            break;
        }
        if hidden.is_none()
            && rest.starts_with('&')
            && let Some(end) = rest.as_bytes().iter().take(13).position(|b| *b == b';')
        {
            let entity = &rest[1..end];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" | "#39" => Some('\''),
                "nbsp" => Some(' '),
                _ => entity
                    .strip_prefix("#x")
                    .or_else(|| entity.strip_prefix("#X"))
                    .and_then(|v| u32::from_str_radix(v, 16).ok())
                    .or_else(|| entity.strip_prefix('#').and_then(|v| v.parse::<u32>().ok()))
                    .and_then(char::from_u32),
            };
            if let Some(c) = decoded {
                if c != '\0' {
                    out.push(c);
                }
                rest = &rest[end + 1..];
                continue;
            }
        }
        let ch = rest.chars().next().expect("nonempty HTML tail");
        if hidden.is_none() && ch != '\0' {
            out.push(ch);
        }
        rest = &rest[ch.len_utf8()..];
    }
    // A short word previously required a two-word slice entry in a temporary
    // Vec. Stream normalization so large HTML does not allocate per-word metadata.
    let mut normalized = String::with_capacity(out.len());
    for word in out.split_whitespace() {
        if !normalized.is_empty() {
            normalized.push(' ');
        }
        normalized.push_str(word);
    }
    normalized
}

pub(crate) async fn missing(
    db: Arc<Database>,
    actor: String,
    account_id: String,
    remote_id: String,
) -> Result<(), ApiError> {
    storage::internal(db, move |tx| {
        let id = storage::source_id("message", &account_id, &remote_id);
        let Some(mut next) = storage::load(tx, &id)? else {
            return Ok(());
        };
        let Some(Data::Message(d)) = &mut next.data else {
            return Err(ApiError::internal());
        };
        if d.remote_missing {
            return Ok(());
        }
        d.remote_missing = true;
        d.folder_ids.clear();
        next.version = next.version.checked_add(1).ok_or_else(ApiError::internal)?;
        apply_effect(
            tx,
            &actor,
            Effect {
                id: random_id()?,
                account_id,
                operation_id: None,
                kind: "source".into(),
                updates: vec![next],
            },
        )?;
        Ok(())
    })
    .await
}

pub(crate) async fn incomplete(
    db: Arc<Database>,
    actor: String,
    account_id: String,
    remote: providers::RemoteMessage,
    code: &'static str,
) -> Result<(), ApiError> {
    let id = storage::source_id("message", &account_id, &remote.id);
    let exists =
        storage::internal(db.clone(), move |tx| Ok(storage::load(tx, &id)?.is_some())).await?;
    if !exists {
        message(
            db.clone(),
            actor.clone(),
            account_id.clone(),
            remote.clone(),
        )
        .await?;
    }
    storage::internal(db, move |tx| {
        let id = storage::source_id("message", &account_id, &remote.id);
        let Some(mut next) = storage::load(tx, &id)? else {
            return Ok(());
        };
        let Some(Data::Message(d)) = &mut next.data else {
            return Err(ApiError::internal());
        };
        d.content_complete = false;
        d.content_error = Some(code.into());
        next.version = next.version.checked_add(1).ok_or_else(ApiError::internal)?;
        apply_effect(
            tx,
            &actor,
            Effect {
                id: random_id()?,
                account_id,
                operation_id: None,
                kind: "source".into(),
                updates: vec![next],
            },
        )?;
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::plain_html;

    #[test]
    fn mail_html_projection_keeps_visible_words_entities_and_whitespace() {
        assert_eq!(
            plain_html(
                "<head>not searchable</head><p title='>'>甲&nbsp;乙</p>\n<script>not searchable</script><style>hidden</style><p>&amp; &#x1F600; &#65; &#0; &unknown;</p>\u{2003}尾\0"
            ),
            "甲 乙 & 😀 A &unknown; 尾"
        );
        assert_eq!(
            plain_html("one <broken quoted='> rest"),
            "one <broken quoted='> rest"
        );
        let input = format!("<div>{}</div>", "a \t\n".repeat(100_000));
        let output = plain_html(&input);
        assert_eq!(output.len(), 199_999);
        assert_eq!(output.split(' ').count(), 100_000);
    }
}
