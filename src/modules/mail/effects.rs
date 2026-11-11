use super::{model::*, storage};
use crate::core::http::{ApiError, Reply};
use rusqlite::Transaction;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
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
                let observed=matches!(o.state,OperationState::Unknown|OperationState::Accepted)&&n.state==OperationState::Confirmed&&effect.kind=="source"&&matches!(o.action,Action::Send{..})&&o.remote_ids.iter().chain(o.remote_draft_id.iter()).any(|id|matches!(current.get(&storage::source_id("message",&o.account_id,id)).and_then(|s|s.data.as_ref()),Some(Data::Message(m)) if m.account_id==o.account_id&&!m.is_draft&&!m.remote_missing&&m.sent_at.is_some()));
                let allowed = if effect.kind == "delivery" {
                    matches!(current.get(&effect.account_id).and_then(|s| s.data.as_ref()), Some(Data::Account(a)) if a.provider == Provider::Hosted)
                        && matches!(o.action, Action::Send { .. })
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
