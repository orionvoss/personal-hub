//! Validate immutable content bytes, search projections, replay commands and remote observations.
//! Provider credentials are checked as authenticated-encryption envelopes only;
//! restore does not require or attempt to recover the installation key.
mod private;
#[cfg(test)]
mod tests;

use super::{
    self as mail, Action, ContextView, Data, Effect, Kind, MessageData, Mutation, Operation,
    Provider, Snapshot,
};
use crate::core::{identity::valid_id, storage::ErrorContext};
use private::validate_private;
use rusqlite::{Connection, Row, Rows, Statement};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const SEARCH_MISMATCH: &str = "mail search differs from saved message content";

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

pub(crate) fn validate_backup(c: &Connection, schema: i32) -> Result<(), String> {
    if schema < 19 {
        return Ok(());
    }
    validate(c)
}

fn validate(c: &Connection) -> Result<(), String> {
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

fn decode_change(row: &Row<'_>, schema: i32) -> Result<Change, String> {
    let encoded: String = row.get(5).context("invalid mail history encoding")?;
    let snapshot: Snapshot =
        serde_json::from_str(&encoded).context("invalid mail history snapshot")?;
    let id: String = row.get(2).context("invalid mail history identity")?;
    let version: i64 = row.get(3).context("invalid mail history version")?;
    let deleted: bool = row.get(4).context("invalid mail history deletion")?;
    if !snapshot.valid()
        || !supported_snapshot(&snapshot, schema)
        || snapshot.id != id
        || snapshot.version != version
        || snapshot.deleted != deleted
        || serde_json::to_string(&snapshot).context("cannot encode mail history")? != encoded
    {
        return Err("inconsistent mail history snapshot".into());
    }
    Ok(Change {
        sequence: row.get(0).context("invalid mail sequence")?,
        device: row.get(1).context("invalid mail history actor")?,
        snapshot,
    })
}

fn next_change(rows: &mut Rows<'_>, schema: i32) -> Result<Option<Change>, String> {
    rows.next()
        .context("cannot read mail history")?
        .map(|row| decode_change(row, schema))
        .transpose()
}

impl Replay {
    fn advance(&mut self, change: Change) -> Result<(), String> {
        let s = change.snapshot;
        let old = self.objects.get(&s.id);
        if !valid_id(&change.device)
            || old.is_some_and(|o| o.deleted || o.kind != s.kind)
            || old.map_or(Some(1), |o| o.version.checked_add(1)) != Some(s.version)
            || (old.is_none() && s.deleted)
        {
            return Err("invalid mail version history".into());
        }
        self.references(&s)?;
        if s.version == 1
            && let Some(Data::Operation(op)) = &s.data
            && let Action::Send {
                draft_id,
                draft_version,
                retry_of,
                ..
            } = &op.action
            && self
                .claims
                .insert(
                    (
                        draft_id.clone(),
                        *draft_version,
                        retry_of.clone().unwrap_or_else(|| "initial".into()),
                    ),
                    s.id.clone(),
                )
                .is_some()
        {
            return Err("duplicate mail send claim in history".into());
        }
        self.objects.insert(s.id.clone(), s);
        self.history_count += 1;
        Ok(())
    }

    fn command_context<'a>(&'a self, device: &'a str, request: &Mutation) -> ContextView<'a> {
        let send_claimed = match &request.operation {
            Operation::Queue {
                action:
                    Action::Send {
                        draft_id,
                        draft_version,
                        retry_of,
                        ..
                    },
                ..
            } => self.claims.contains_key(&(
                draft_id.clone(),
                *draft_version,
                retry_of.clone().unwrap_or_else(|| "initial".into()),
            )),
            _ => false,
        };
        ContextView {
            objects: &self.objects,
            blobs: &self.blobs,
            actor_id: device,
            send_claimed,
        }
    }

    fn check_changes(
        &mut self,
        c: &Connection,
        reference: i64,
        device: &str,
        updates: &[Snapshot],
    ) -> Result<Vec<Value>, String> {
        let last = reference
            .checked_add(updates.len() as i64)
            .ok_or("mail sequence overflow")?;
        let mut query=c.prepare("SELECT sequence,device_id,mail_id,version,deleted,mail_data FROM sync_changes WHERE sequence>?1 AND sequence<=?2 ORDER BY sequence").context("cannot inspect mail receipt history")?;
        let mut rows = query
            .query((reference, last))
            .context("cannot read mail receipt history")?;
        let mut result = Vec::new();
        for (index, expected) in updates.iter().enumerate() {
            let change =
                next_change(&mut rows, self.schema)?.ok_or("mail receipt is missing history")?;
            if change.sequence != reference + index as i64 + 1
                || change.device != device
                || change.snapshot != *expected
                || !self.covered.insert(change.sequence)
            {
                return Err("mail receipt differs from history or duplicates a change".into());
            }
            result.push(json!({"mail":expected,"sequence":change.sequence}));
        }
        Ok(result)
    }

    fn references(&self, s: &Snapshot) -> Result<(), String> {
        if s.blob_refs()
            .iter()
            .any(|r| self.blobs.get(&r.hash) != Some(&r.bytes))
        {
            return Err("mail snapshot references missing or inconsistent content".into());
        }
        if let Some(account) = s.account_id().filter(|_| s.kind != Kind::Account)
            && !matches!(
                self.objects.get(account).and_then(|a| a.data.as_ref()),
                Some(Data::Account(_))
            )
        {
            return Err("mail snapshot references an invalid account".into());
        }
        if let Some(Data::Message(m)) = &s.data {
            let provider = self.objects.get(&m.account_id).and_then(|a| match &a.data {
                Some(Data::Account(a)) => Some(a.provider),
                _ => None,
            });
            if m.content_complete
                && (m.attachments.iter().any(|a| a.blob.is_none())
                    || (matches!(
                        provider,
                        Some(Provider::Graph | Provider::Gmail | Provider::Hosted)
                    ) && m.mime.is_none()))
            {
                return Err("mail content is marked complete without saved bytes".into());
            }
        }
        Ok(())
    }
}

fn validate_blobs(c: &Connection) -> Result<BTreeMap<String, u64>, String> {
    let mut result = BTreeMap::new();
    let mut statement = c
        .prepare("SELECT hash,byte_length,bytes FROM mail_blobs")
        .context("cannot inspect mail blobs")?;
    let mut rows = statement.query([]).context("cannot read mail blobs")?;
    while let Some(row) = rows.next().context("cannot read mail blob")? {
        let key: String = row.get(0).context("invalid mail blob hash")?;
        let length = u64::try_from(row.get::<_, i64>(1).context("invalid mail blob length")?)
            .map_err(|_| "invalid mail blob length")?;
        let bytes = row
            .get_ref(2)
            .context("invalid mail blob bytes")?
            .as_blob()
            .context("invalid mail blob bytes")?;
        if length > 32 * 1024 * 1024
            || bytes.len() as u64 != length
            || !hash(&key)
            || Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
                != key
        {
            return Err("mail blob bytes, hash or length disagree".into());
        }
        result.insert(key, length);
    }
    Ok(result)
}

fn validate_relations(c: &Connection, replay: &Replay) -> Result<(), String> {
    let mut expected = BTreeMap::new();
    for s in replay.objects.values() {
        match &s.data {
            Some(Data::Folder(d)) => {
                expected.insert(
                    (
                        d.account_id.clone(),
                        "folder".to_owned(),
                        d.remote_id.clone(),
                    ),
                    s.id.clone(),
                );
            }
            Some(Data::Message(d)) => {
                expected.insert(
                    (
                        d.account_id.clone(),
                        "message".to_owned(),
                        d.remote_id.clone(),
                    ),
                    s.id.clone(),
                );
                for folder in &d.folder_ids {
                    if !matches!(replay.objects.get(folder).and_then(|s|s.data.as_ref()),Some(Data::Folder(f)) if f.account_id==d.account_id)
                    {
                        return Err("mail message belongs to an invalid folder".into());
                    }
                }
            }
            _ => {}
        }
    }
    let mut actual = BTreeMap::new();
    let mut query = c
        .prepare("SELECT account_id,kind,remote_id,object_id FROM mail_remote_ids")
        .context("cannot inspect mail source identities")?;
    let mut rows = query
        .query([])
        .context("cannot read mail source identities")?;
    while let Some(row) = rows.next().context("cannot read mail source identity")? {
        let account: String = row.get(0).context("invalid mail source account")?;
        let kind: String = row.get(1).context("invalid mail source kind")?;
        let remote: String = row.get(2).context("invalid mail source identity")?;
        let id: String = row.get(3).context("invalid mail source object")?;
        if id != mail::storage::source_id(&kind, &account, &remote) {
            return Err("mail source identity hash differs".into());
        }
        actual.insert((account, kind, remote), id);
    }
    if actual != expected {
        return Err("mail source mappings differ from objects".into());
    }
    validate_search(c, &replay.objects)?;
    let mut claims = BTreeMap::new();
    let mut query = c
        .prepare("SELECT draft_id,draft_version,attempt_key,operation_id FROM mail_send_claims")
        .context("cannot inspect mail send claims")?;
    let mut rows = query.query([]).context("cannot read mail send claims")?;
    while let Some(row) = rows.next().context("cannot read mail send claim")? {
        claims.insert(
            (
                row.get::<_, String>(0).context("invalid send draft")?,
                row.get::<_, i64>(1).context("invalid send draft version")?,
                row.get::<_, String>(2).context("invalid send attempt")?,
            ),
            row.get::<_, String>(3).context("invalid send operation")?,
        );
    }
    if claims != replay.claims {
        return Err("mail send claims differ from queued history".into());
    }
    validate_draft_links(c, &replay.objects)?;
    private::validate_cursors(c, &replay.objects)?;
    Ok(())
}

fn validate_draft_links(
    c: &Connection,
    objects: &BTreeMap<String, Snapshot>,
) -> Result<(), String> {
    let mut query=c.prepare("SELECT draft_id,account_id,remote_id,draft_version,remote_revision FROM mail_draft_links").context("cannot inspect remote draft links")?;
    let mut rows = query.query([]).context("cannot read remote draft links")?;
    while let Some(row) = rows.next().context("cannot read remote draft link")? {
        let draft: String = row.get(0).context("invalid linked draft")?;
        let account_id: String = row.get(1).context("invalid linked draft account")?;
        let remote: String = row.get(2).context("invalid linked remote draft")?;
        let version: i64 = row.get(3).context("invalid linked draft version")?;
        let revision: Option<String> = row.get(4).context("invalid linked draft revision")?;
        if !matches!(
            account(objects, &account_id)?.provider,
            Provider::Graph | Provider::Gmail
        ) || !bounded(&remote, 4096)
            || revision.as_ref().is_some_and(|s| !bounded(s, 4096))
            || version < 1
            || !objects
                .get(&draft)
                .is_some_and(|s| s.kind == Kind::Draft && s.version >= version)
        {
            return Err("invalid remote draft link".into());
        }
        let matched = objects.values().any(|s| match &s.data {
            Some(Data::Operation(op))
                if op.account_id == account_id && op.remote_draft_id.as_ref() == Some(&remote) =>
            {
                match &op.action {
                    Action::SaveDraft {
                        draft_id,
                        draft_version,
                    }
                    | Action::Send {
                        draft_id,
                        draft_version,
                        ..
                    } => {
                        *draft_id == draft
                            && *draft_version == version
                            && op
                                .frozen_draft
                                .as_ref()
                                .is_some_and(|d| d.account_id == account_id)
                    }
                    _ => false,
                }
            }
            _ => false,
        });
        if !matched {
            return Err("remote draft link has no matching operation evidence".into());
        }
    }
    Ok(())
}

// Rebuild and compare one search projection at a time, without retaining mailbox bodies.
fn validate_search(c: &Connection, objects: &BTreeMap<String, Snapshot>) -> Result<(), String> {
    // SQLite BINARY ordering matches the BTreeMap's UTF-8 byte ordering.
    let mut query = c
        .prepare("SELECT object_id,text FROM mail_message_search ORDER BY object_id COLLATE BINARY")
        .context("cannot inspect mail search")?;
    let mut rows = query.query([]).context("cannot read mail search")?;
    let mut bodies = c
        .prepare("SELECT bytes FROM mail_blobs WHERE hash=?1")
        .context("cannot read mail body")?;
    for (id, snapshot) in objects {
        let Some(Data::Message(message)) = &snapshot.data else {
            continue;
        };
        let row = rows
            .next()
            .context("cannot read mail search row")?
            .ok_or(SEARCH_MISMATCH)?;
        let actual_id = row
            .get_ref(0)
            .context("invalid mail search identity")?
            .as_str()
            .context("invalid mail search identity")?;
        let actual_text = row
            .get_ref(1)
            .context("invalid mail search text")?
            .as_str()
            .context("invalid mail search text")?;
        if actual_id != id || actual_text != search_projection(&mut bodies, message)? {
            return Err(SEARCH_MISMATCH.into());
        }
    }
    if rows
        .next()
        .context("cannot read mail search row")?
        .is_some()
    {
        return Err(SEARCH_MISMATCH.into());
    }
    Ok(())
}

fn search_projection(bodies: &mut Statement<'_>, message: &MessageData) -> Result<String, String> {
    let body = if let Some(body) = &message.body {
        let mut rows = bodies
            .query([&body.hash])
            .context("cannot read mail body")?;
        let row = rows
            .next()
            .context("cannot read mail body")?
            .ok_or("cannot read mail body")?;
        let bytes = row
            .get_ref(0)
            .context("cannot read mail body")?
            .as_blob()
            .context("cannot read mail body")?;
        serde_json::from_slice::<Value>(bytes).context("invalid stored mail body")?
    } else {
        Value::Null
    };
    Ok(mail::storage::search_text(message, &body))
}
