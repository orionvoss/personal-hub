//! Validate immutable bytes and replay local commands and remote observations.
//! Provider credentials are checked as authenticated-encryption envelopes only;
//! restore does not require or attempt to recover the installation key.
mod content;
mod private;
mod replay;
mod search;
#[cfg(test)]
mod tests;

use super::super::error::Context as ErrorContext;
use crate::{
    core::identity::valid_id,
    modules::mail::{self, Data, Effect, Mutation, Snapshot},
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

use content::{validate_blobs, validate_relations};
use private::validate_private;
use replay::next_change;
struct Change {
    sequence: i64,
    device: String,
    snapshot: Snapshot,
}
type Claim = (String, i64, String);

fn hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn bounded(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && !s.chars().any(char::is_control)
}

struct Replay {
    schema: i32,
    objects: BTreeMap<String, Snapshot>,
    blobs: BTreeMap<String, u64>,
    claims: BTreeMap<Claim, String>,
    covered: BTreeSet<i64>,
    history_count: usize,
}

fn account<'a>(
    objects: &'a BTreeMap<String, Snapshot>,
    id: &str,
) -> Result<&'a mail::AccountData, String> {
    match objects.get(id).and_then(|s| s.data.as_ref()) {
        Some(Data::Account(a)) => Ok(a),
        _ => Err("mail private state references an invalid account".into()),
    }
}

fn supported_snapshot(snapshot: &Snapshot, schema: i32) -> bool {
    schema >= 23
        || match &snapshot.data {
            Some(Data::Account(a)) => {
                !matches!(a.provider, mail::Provider::Gmail | mail::Provider::Hosted)
            }
            Some(Data::Message(m)) => m.thread_id.is_none() && m.bcc.is_empty(),
            Some(Data::Operation(o)) => {
                !o.phase.starts_with("smtp_")
                    && o.base_message
                        .as_ref()
                        .is_none_or(|m| m.thread_id.is_none() && m.bcc.is_empty())
            }
            _ => true,
        }
}

pub(super) fn validate(c: &Connection) -> Result<(), String> {
    let schema: i32 = c
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .context("cannot read mail schema version")?;
    let blobs = validate_blobs(c)?;
    let high: i64 = c
        .query_row(
            "SELECT coalesce(max(sequence),0) FROM sync_changes",
            [],
            |r| r.get(0),
        )
        .context("cannot read mail high watermark")?;
    let mut replay = Replay {
        schema,
        objects: BTreeMap::new(),
        blobs,
        claims: BTreeMap::new(),
        covered: BTreeSet::new(),
        history_count: 0,
    };
    let mut history=c.prepare("SELECT sequence,device_id,mail_id,version,deleted,mail_data FROM sync_changes WHERE entity_type='mail' ORDER BY sequence").context("cannot inspect mail history")?;
    let mut history = history.query([]).context("cannot read mail history")?;
    let mut next = next_change(&mut history, schema)?;
    // Conflicts at a given reference observe the same pre-state as a successful
    // command at that reference. Never advance state merely by reading a receipt.
    let rule_column = if schema >= 21 { "rule_version" } else { "1" };
    let mut receipts=c.prepare(&format!("SELECT reference_sequence,0,device_id,request_id,request_json,response_status,response_json,NULL,NULL,{rule_column} FROM mail_requests UNION ALL SELECT reference_sequence,1,actor_device_id,id,observation_json,200,response_json,account_id,operation_id,NULL FROM mail_effect_receipts ORDER BY 1,2,3,4")).context("cannot inspect mail receipts")?;
    let mut receipts = receipts.query([]).context("cannot read mail receipts")?;
    while let Some(row) = receipts.next().context("cannot read mail receipt")? {
        let reference: i64 = row.get(0).context("invalid mail receipt reference")?;
        let effect: bool = row.get(1).context("invalid mail receipt type")?;
        let device: String = row.get(2).context("invalid mail receipt actor")?;
        let key: String = row.get(3).context("invalid mail receipt key")?;
        let encoded: String = row.get(4).context("invalid mail request encoding")?;
        let status: u16 = row.get(5).context("invalid mail response status")?;
        let response: String = row.get(6).context("invalid mail response encoding")?;
        if !valid_id(&device) || !valid_id(&key) || !(0..=high).contains(&reference) {
            return Err("invalid mail receipt identity or reference".into());
        }
        while next.as_ref().is_some_and(|n| n.sequence <= reference) {
            replay.advance(next.take().unwrap())?;
            next = next_change(&mut history, schema)?;
        }
        let expected = if effect {
            let observation: Effect =
                serde_json::from_str(&encoded).context("invalid mail observation")?;
            let account: String = row.get(7).context("invalid mail observation account")?;
            let operation: Option<String> =
                row.get(8).context("invalid mail observation operation")?;
            if (schema < 23 && observation.kind == "delivery")
                || observation
                    .updates
                    .iter()
                    .any(|s| !supported_snapshot(s, schema))
                || observation.id != key
                || observation.account_id != account
                || observation.operation_id != operation
                || serde_json::to_string(&observation).context("cannot encode mail observation")?
                    != encoded
            {
                return Err("noncanonical or inconsistent mail observation".into());
            }
            mail::validate_effect(&observation, &replay.objects, &replay.blobs)
                .map_err(|_| "invalid mail observation transition")?;
            let changes = replay.check_changes(c, reference, &device, &observation.updates)?;
            json!({"effect_id":key,"changes":changes})
        } else {
            let mut request: Mutation =
                serde_json::from_str(&encoded).context("invalid mail request")?;
            request.normalize().map_err(|_| "invalid mail command")?;
            if request.request_id != key
                || serde_json::to_string(&request).context("cannot encode mail request")? != encoded
            {
                return Err("noncanonical mail request".into());
            }
            let ctx = replay.command_context(&device, &request);
            let current = replay.objects.get(&request.mail_object_id);
            let rules = mail::RuleVersion::try_from(
                row.get::<_, i64>(9)
                    .context("invalid mail receipt rule version")?,
            )?;
            if schema < 23 && rules == mail::RuleVersion::MultiProvider {
                return Err("mail receipt rules exceed schema version".into());
            }
            if rules != mail::RuleVersion::MultiProvider
                && matches!(
                    request.operation,
                    mail::Operation::DisconnectAccount {}
                        | mail::Operation::CreateAccount {
                            provider: mail::Provider::Gmail | mail::Provider::Hosted,
                            ..
                        }
                )
            {
                return Err("mail command exceeds receipt rule version".into());
            }
            match request.apply_with_rules(current, &ctx, rules) {
                Ok(candidate) => {
                    if status != 200 {
                        return Err("invalid successful mail receipt status".into());
                    }
                    replay
                        .check_changes(c, reference, &device, &[candidate])?
                        .remove(0)
                }
                Err(code) => {
                    if status != 409
                        || matches!(code, "version_exhausted" | "mail_attachment_unavailable")
                    {
                        return Err("invalid failed mail receipt status".into());
                    }
                    json!({"error":code,"current":current})
                }
            }
        };
        if serde_json::from_str::<Value>(&response).context("invalid mail response JSON")?
            != expected
        {
            return Err("mail command and response disagree".into());
        }
    }
    while let Some(change) = next.take() {
        replay.advance(change)?;
        next = next_change(&mut history, schema)?;
    }
    if replay.covered.len() != replay.history_count {
        return Err("mail history lacks exact receipt coverage".into());
    }
    let mut actual = BTreeMap::new();
    let mut objects = c
        .prepare("SELECT id,kind,version,deleted,data FROM mail_objects")
        .context("cannot inspect mail objects")?;
    let mut objects = objects.query([]).context("cannot read mail objects")?;
    while let Some(row) = objects.next().context("cannot read mail object")? {
        let snapshot = Snapshot::from_row(row).context("invalid mail stored object")?;
        let raw: Option<String> = row.get(4).context("invalid mail stored data")?;
        if !snapshot.valid()
            || !supported_snapshot(&snapshot, schema)
            || raw
                != snapshot
                    .data
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()
                    .context("cannot encode mail object")?
        {
            return Err("noncanonical mail stored object".into());
        }
        actual.insert(snapshot.id.clone(), snapshot);
    }
    if actual != replay.objects {
        return Err("mail objects differ from final history".into());
    }
    validate_relations(c, &replay)?;
    validate_private(c, &replay.objects)?;
    Ok(())
}
